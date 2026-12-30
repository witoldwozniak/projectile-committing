//! Used like a person would, without a window.

use std::time::Duration;

use super::samples::{Ends, LAUNCH_LINK, LINKS, PAGE_LINK, WEB_LINK};
use super::scenes::{KEY, SIZE, Window, draw, window};
use super::*;
use crate::Pdfs;
use host::{Done, Stage};
use rune::{AppSpec, Env, Key, KeyEvent, Mods, Runtime};

const FRAME: f64 = 1.0 / 60.0;

type Drawn = Runtime<Window>;

/// A window that shows `bytes`, and polls as the app does.
fn shown(bytes: Vec<u8>) -> Drawn {
    let mut pdf = Pdf::new("ses_first", KEY, Copies::default().keeper(), std::sync::Arc::new(|| {}));
    pdf.read(Ok(bytes));
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        poll: Some(|s: &mut Window, _, tx| s.pdf_mut(KEY).is_some_and(|pdf| pdf.poll(tx))),
        ..AppSpec::new("test", SIZE, || unreachable!("the state is made below"), draw)
    };
    let mut drawn = spec.with_state(window(Look::dark(), pdf)).headless_runtime(SIZE, Env::new(true, 1.0));
    until(&mut drawn, "it is open", |drawn| !matches!(pdf_of(drawn).content, Content::Opening(_)));
    drawn
}

fn pdf_of(drawn: &Drawn) -> &Pdf {
    drawn.state.pdf(KEY).expect("it is still open")
}

fn viewer(drawn: &Drawn) -> &Viewer {
    match &pdf_of(drawn).content {
        Content::Open(viewer) => viewer,
        Content::Broken(why) => panic!("{why}"),
        Content::Ended(end) => panic!("{end:?}"),
        Content::Unprotected => panic!("the process can't be shut in"),
        Content::Waiting | Content::Opening(_) => panic!("it is still opening"),
    }
}

/// Draws until `is` holds.
fn until(drawn: &mut Drawn, what: &str, is: impl Fn(&Drawn) -> bool) {
    let started = std::time::Instant::now();
    while !is(drawn) {
        assert!(started.elapsed() < Duration::from_secs(15), "waited too long until {what}");
        drawn.frame(FRAME);
        std::thread::sleep(Duration::from_millis(2));
    }
    frames(drawn, 3);
}

fn frames(drawn: &mut Drawn, count: usize) {
    for _ in 0..count {
        drawn.frame(FRAME);
    }
}

fn press(drawn: &mut Drawn, key: Key, mods: Mods) {
    drawn.key(KeyEvent { key, mods });
    drawn.frame(FRAME);
}

/// Clicks into the pages, so that they get the keys.
fn focus(drawn: &mut Drawn) {
    click_at(drawn, (SIZE.0 - 30.0, 500.0));
}

/// Ctrl and a letter, or ⌘ on a Mac.
fn command(drawn: &mut Drawn, letter: char) {
    press(drawn, Key::Command(letter), Mods { cmd: true, ctrl: !cfg!(target_os = "macos"), ..Mods::NONE });
}

fn search(drawn: &mut Drawn, words: &str) {
    focus(drawn);
    command(drawn, 'f');
    press(drawn, Key::Text(words.into()), Mods::NONE);
    until(drawn, "the search ends", |drawn| !viewer(drawn).searching());
}

/// Waits until the pages on screen can be clicked.
fn read(drawn: &mut Drawn) {
    until(drawn, "the pages are read", |drawn| !viewer(drawn).is_busy());
}

/// Where `at` of the first page is in the window, at its beginning.
fn on_first_page(drawn: &Drawn, (x, y): (f32, f32)) -> (f32, f32) {
    let (left, top) = viewer(drawn).corner(0);
    let zoom = viewer(drawn).zoom();
    (left + x * zoom, size::HEADING + size::LINE + top + y * zoom)
}

fn click_at(drawn: &mut Drawn, (x, y): (f32, f32)) {
    drawn.pointer_move(x, y);
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    drawn.frame(FRAME);
}

#[test]
fn a_long_pdf_goes_from_page_to_page() {
    let mut drawn = shown(samples::long(40));
    assert!(host::words(&mut drawn).contains("Page 1 of 40"));
    host::click(&mut drawn, &format!("pdf-next-{KEY}"));
    assert_eq!(viewer(&drawn).page(), 1);
    host::click(&mut drawn, &format!("pdf-before-{KEY}"));
    host::click(&mut drawn, &format!("pdf-before-{KEY}"));
    assert_eq!(viewer(&drawn).page(), 0, "there is none before the first");
    drawn.wheel_xy(400.0, 500.0, 0.0, -3000.0);
    until(&mut drawn, "the wheel scrolls", |drawn| viewer(drawn).page() >= 1);
    // The pages take the keys once they were clicked.
    click_at(&mut drawn, (400.0, 500.0));
    press(&mut drawn, Key::End, Mods::NONE);
    assert_eq!(viewer(&drawn).page(), 39);
    host::click(&mut drawn, &format!("pdf-next-{KEY}"));
    assert_eq!(viewer(&drawn).page(), 39, "there is none after the last");
    assert!(host::words(&mut drawn).contains("Page 40 of 40"));
}

#[test]
fn it_grows_shrinks_and_fits() {
    let mut drawn = shown(samples::long(3));
    let fit = viewer(&drawn).zoom();
    host::click(&mut drawn, &format!("pdf-larger-{KEY}"));
    assert!(viewer(&drawn).zoom() > fit);
    host::click(&mut drawn, &format!("pdf-smaller-{KEY}"));
    host::click(&mut drawn, &format!("pdf-smaller-{KEY}"));
    assert!(viewer(&drawn).zoom() < fit);
    host::click(&mut drawn, &format!("pdf-fit-{KEY}"));
    assert_eq!(viewer(&drawn).fit(), Fit::Page);
    let (_, top) = viewer(&drawn).corner(0);
    assert!(842.0 * viewer(&drawn).zoom() + 2.0 * top <= SIZE.1 - size::HEADING, "the whole page is there");
    host::click(&mut drawn, &format!("pdf-fit-{KEY}"));
    assert!((viewer(&drawn).zoom() - fit).abs() < 0.01);
}

#[test]
fn the_search_finds_every_match_and_goes_around() {
    let mut drawn = shown(samples::long(40));
    search(&mut drawn, "BEACON");
    assert_eq!(viewer(&drawn).matches(), (Some(0), 8), "one on every fifth page, in small letters");
    assert_eq!(viewer(&drawn).page(), 4);
    let mut pages = Vec::new();
    for _ in 0..8 {
        press(&mut drawn, Key::Enter, Mods::NONE);
        pages.push(viewer(&drawn).page());
    }
    assert_eq!(pages, [9, 14, 19, 24, 29, 34, 39, 4]);
    press(&mut drawn, Key::Enter, Mods::SHIFT);
    assert_eq!(viewer(&drawn).page(), 39, "and back around");
    press(&mut drawn, Key::Escape, Mods::NONE);
    assert_eq!(viewer(&drawn).matches(), (None, 0));
    assert!(!pdf_of(&drawn).finding);
}

#[test]
fn a_search_without_a_match_says_so() {
    let mut drawn = shown(samples::long(6));
    search(&mut drawn, "submarine");
    assert_eq!(viewer(&drawn).matches(), (None, 0));
    let said = rune::labels::label(rune::Label::NoMatches);
    assert!(host::words(&mut drawn).contains(&said), "{}", host::words(&mut drawn));
}

#[test]
fn a_scan_is_drawn_and_says_why_nothing_is_found() {
    let mut drawn = shown(samples::scanned(2));
    assert_eq!(viewer(&drawn).pages(), 2);
    until(&mut drawn, "the scan is drawn", |drawn| viewer(drawn).drawn() > 0);
    search(&mut drawn, "lamp");
    assert!(host::words(&mut drawn).contains("This is a scan"));
    // The same words in the document that it was made from are text.
    let mut text = shown(samples::long(2));
    search(&mut text, "lamp");
    assert!(viewer(&text).matches().1 > 0);
    assert!(!host::words(&mut text).contains("This is a scan"));
}

#[test]
fn a_broken_file_shows_a_message() {
    let whole = samples::long(3);
    let cases: [(&str, Vec<u8>, &str); 5] = [
        ("nothing", Vec::new(), "It isn't a PDF, or it is damaged"),
        ("a damaged key", samples::locked_oddly(), "Its encryption is damaged"),
        ("other bytes", b"<html>404 Not Found</html>".to_vec(), "It isn't a PDF, or it is damaged"),
        ("only its beginning", whole[..600].to_vec(), "It is damaged: its end is missing"),
        ("locked", samples::locked(), "It is locked"),
    ];
    for (what, bytes, words) in cases {
        let mut drawn = shown(bytes);
        let Content::Broken(why) = &pdf_of(&drawn).content else { panic!("{what} opens") };
        assert!(why.starts_with(words), "{what}: {why}");
        let why = why.clone();
        assert!(host::words(&mut drawn).contains(&why), "{what} is on screen");
        // What needs pages does nothing, and what comes next is shown.
        command(&mut drawn, 'f');
        drawn.state.pdf_mut(KEY).unwrap().read(Ok(whole.clone()));
        until(&mut drawn, "the whole file is there", |drawn| matches!(pdf_of(drawn).content, Content::Open(_)));
    }
    let mut drawn = shown(whole);
    drawn.state.pdf_mut(KEY).unwrap().read(Err("There is no file docs/handbook.pdf.".into()));
    until(&mut drawn, "the new one is there", |drawn| matches!(pdf_of(drawn).content, Content::Broken(_)));
    assert!(host::words(&mut drawn).contains("There is no file docs/handbook.pdf."));
}

/// Whatever is wrong inside a file, it opens or says why not, and its pages can be drawn and searched.
#[test]
fn no_damage_stops_the_app() {
    let whole = [samples::long(3), samples::scanned(1)];
    let mut random = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |below: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random % below as u64) as usize
    };
    let (mut opened, mut refused) = (0, 0);
    for case in 0..60 {
        // The picture of the scan is most of its file, and damage there is only another shade.
        let mut bytes = whole[usize::from(case % 6 == 5)].clone();
        for _ in 0..1 + next(40) {
            let at = next(bytes.len());
            bytes[at] = next(256) as u8;
        }
        if case % 3 == 0 {
            bytes.truncate(next(bytes.len()));
        }
        let mut pdf = Pdf::new("ses_first", KEY, Copies::default().keeper(), std::sync::Arc::new(|| {}));
        pdf.read(Ok(bytes));
        pdf.settle(SIZE, 1.0);
        match &mut pdf.content {
            Content::Open(viewer) => {
                opened += 1;
                viewer.search("lamp");
                viewer.go_to(usize::MAX);
                pdf.settle(SIZE, 1.0);
            }
            Content::Broken(why) => {
                refused += 1;
                assert!(!why.is_empty());
            }
            Content::Ended(end) => panic!("case {case}: {end:?}"),
            Content::Unprotected => panic!("the process can't be shut in"),
            Content::Waiting | Content::Opening(_) => panic!("case {case} is still opening"),
        }
    }
    assert!(opened > 10 && refused > 2, "both happen: {opened} opened, {refused} refused");
}

#[test]
fn a_newer_version_of_the_file_keeps_the_page() {
    let mut drawn = shown(samples::long(40));
    focus(&mut drawn);
    command(&mut drawn, 'f');
    press(&mut drawn, Key::Escape, Mods::NONE);
    press(&mut drawn, Key::End, Mods::NONE);
    host::click(&mut drawn, &format!("pdf-before-{KEY}"));
    assert_eq!(viewer(&drawn).page(), 38);
    for (pages, there) in [(41, 38), (12, 11), (40, 11)] {
        drawn.state.pdf_mut(KEY).unwrap().read(Ok(samples::long(pages)));
        until(&mut drawn, "the new one is drawn", |drawn| viewer(drawn).pages() == pages && viewer(drawn).drawn() > 0);
        assert_eq!(viewer(&drawn).page(), there, "of {pages}");
    }
}

#[test]
fn links_go_where_the_window_allows() {
    let mut drawn = shown(samples::long(8));
    let at = |drawn: &Drawn, link| on_first_page(drawn, link);
    // All three are at the bottom of the page.
    host::click(&mut drawn, &format!("pdf-fit-{KEY}"));
    read(&mut drawn);
    let web = at(&drawn, WEB_LINK);
    click_at(&mut drawn, web);
    assert_eq!(drawn.state.done, [Done::Followed("https://example.org/tides".into(), false)]);
    drawn.state.done.clear();
    let launch = at(&drawn, LAUNCH_LINK);
    click_at(&mut drawn, launch);
    let [Done::Said(words)] = &drawn.state.done[..] else { panic!("{:?}", drawn.state.done) };
    assert!(words.contains("wants to start a program"), "{words}");
    drawn.state.done.clear();
    let page = at(&drawn, PAGE_LINK);
    click_at(&mut drawn, page);
    assert_eq!((viewer(&drawn).page(), &drawn.state.done[..]), (6, &[][..]));
    command(&mut drawn, '[');
    assert_eq!(viewer(&drawn).page(), 0, "and back");
}

#[test]
fn what_is_selected_can_be_copied() {
    let mut drawn = shown(samples::long(2));
    read(&mut drawn);
    let (from, to) = (on_first_page(&drawn, (60.0, 102.0)), on_first_page(&drawn, (500.0, 102.0)));
    drawn.pointer_down(from.0, from.1);
    drawn.pointer_move(to.0, to.1);
    drawn.pointer_up(to.0, to.1);
    until(&mut drawn, "it is selected", |drawn| viewer(drawn).is_selected());
    command(&mut drawn, 'c');
    let copied = copied(&mut drawn);
    assert_eq!(copied, "The keeper's handbook");
}

/// Draws until something is copied.
fn copied(drawn: &mut Drawn) -> String {
    let started = std::time::Instant::now();
    loop {
        assert!(started.elapsed() < Duration::from_secs(60), "it is copied in time");
        drawn.frame(FRAME);
        if let Some(copied) = drawn.take_copy_request() {
            return copied.content().text().to_owned();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn all_can_be_copied_at_once_without_waiting_for_the_marks() {
    let mut drawn = shown(samples::long(60));
    read(&mut drawn);
    focus(&mut drawn);
    command(&mut drawn, 'a');
    command(&mut drawn, 'c');
    let copied = copied(&mut drawn);
    assert!(copied.starts_with("The keeper's handbook"), "{}", &copied[..60]);
    assert_eq!(copied.matches("The beacon on the north rock").count(), 12, "each page is there once");
    assert!(copied.trim_end().ends_with("60"), "up to the number of the last page");
    assert!(!viewer(&drawn).is_copying());
}

/// So many pages that it takes a while.
fn copies_long() -> Drawn {
    let mut drawn = shown(samples::long(400));
    read(&mut drawn);
    focus(&mut drawn);
    command(&mut drawn, 'a');
    command(&mut drawn, 'c');
    until(&mut drawn, "it says how far it is", |drawn| viewer(drawn).copying().is_some());
    drawn
}

#[test]
fn a_long_copy_says_how_far_it_is_and_can_be_stopped() {
    let stops: [&dyn Fn(&mut Drawn); 2] = [&|drawn| host::click(drawn, &format!("pdf-stop-copying-{KEY}")), &|drawn| {
        press(drawn, Key::Escape, Mods::NONE)
    }];
    for stop in stops {
        let mut drawn = copies_long();
        let words = host::words(&mut drawn);
        assert!(words.contains("Copying … ") && words.contains(" of 400 pages"), "{words}");
        stop(&mut drawn);
        assert!(!host::words(&mut drawn).contains("Copying"));
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_millis(1500) {
            drawn.frame(FRAME);
            assert!(drawn.take_copy_request().is_none(), "what was copied before stays");
            std::thread::sleep(Duration::from_millis(5));
        }
        // It is still selected, and the next copy works.
        assert!(viewer(&drawn).is_selected());
        command(&mut drawn, 'c');
        assert_eq!(copied(&mut drawn).matches("The beacon on the north rock").count(), 80);
    }
}

#[test]
fn the_document_can_be_used_while_it_copies() {
    let mut drawn = copies_long();
    // Asked again, it doesn't begin anew.
    let done = viewer(&drawn).copying().unwrap();
    command(&mut drawn, 'c');
    assert!(viewer(&drawn).copying().unwrap() >= done);
    press(&mut drawn, Key::End, Mods::NONE);
    read(&mut drawn);
    // Beside what says how far it is.
    let (x, y) = (600.0, SIZE.1 - 70.0);
    drawn.pointer_down(x, y);
    drawn.pointer_move(x + 100.0, y - 200.0);
    drawn.pointer_up(x + 100.0, y - 200.0);
    until(&mut drawn, "something else is selected", |drawn| viewer(drawn).picks_settled());
    assert!(viewer(&drawn).is_copying(), "it goes on with what was selected when it began");
    assert_eq!(copied(&mut drawn).matches("The beacon on the north rock").count(), 80);
}

#[test]
fn a_long_copy_does_not_replace_what_was_copied_meanwhile() {
    for answer in ["copy-now", "copy-known"] {
        let mut drawn = copies_long();
        viewer(&drawn).copies_elsewhere();
        until(&mut drawn, "it ends", |drawn| !viewer(drawn).is_copying());
        assert!(drawn.take_copy_request().is_none(), "it isn't on the clipboard");
        let words = host::words(&mut drawn);
        assert!(words.contains("400 pages are ready to copy. You copied something else"), "{words}");
        // Nor does it go away with its tab.
        drawn.update(|s, _| s.pdf_mut(KEY).unwrap().is_seen(false));
        assert!(pdf_of(&drawn).unseen().is_none());
        host::click(&mut drawn, &format!("pdf-{answer}-{KEY}"));
        let request = drawn.take_copy_request();
        assert_eq!(request.is_some(), answer == "copy-now");
        if let Some(copied) = request {
            assert_eq!(copied.content().text().matches("The beacon on the north rock").count(), 80);
        }
        assert!(!host::words(&mut drawn).contains("ready to copy"));
        assert!(pdf_of(&drawn).unseen().is_some(), "nothing holds it any more");
    }
}

#[test]
fn too_much_text_is_not_copied_and_the_document_stays() {
    let mut drawn = shown(samples::long(700));
    read(&mut drawn);
    focus(&mut drawn);
    command(&mut drawn, 'a');
    command(&mut drawn, 'c');
    until(&mut drawn, "it ends", |drawn| !viewer(drawn).is_copying());
    assert!(host::words(&mut drawn).contains("it is too much text at once"));
    assert!(drawn.take_copy_request().is_none());
    host::click(&mut drawn, &format!("pdf-copy-known-{KEY}"));
    assert!(!host::words(&mut drawn).contains("too much text"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_copy_that_is_lost_says_so() {
    let mut drawn = copies_long();
    let process = viewer(&drawn).process();
    assert!(std::process::Command::new("kill").args(["-9", &process.to_string()]).status().unwrap().success());
    until(&mut drawn, "it is told", |drawn| viewer(drawn).copy_ended().is_some());
    assert!(host::words(&mut drawn).contains("Nothing was copied: it was interrupted"));
}

#[test]
fn a_long_search_says_that_its_count_is_not_the_last() {
    let mut drawn = shown(samples::long(400));
    focus(&mut drawn);
    command(&mut drawn, 'f');
    press(&mut drawn, Key::Text("lamp".into()), Mods::NONE);
    until(&mut drawn, "it found some", |drawn| viewer(drawn).matches().1 > 0);
    assert!(viewer(&drawn).searching(), "there is more to search");
    let words = host::words(&mut drawn);
    assert!(words.contains("1 of ") && words.contains(" so far"), "{words}");
    until(&mut drawn, "the search ends", |drawn| !viewer(drawn).searching());
    assert!(!host::words(&mut drawn).contains("so far"));
}

#[test]
fn a_file_without_its_end_says_so() {
    let mut drawn = shown(samples::cut());
    read(&mut drawn);
    assert!(host::words(&mut drawn).contains("This file is damaged: its end is missing"));
    assert!(!host::words(&mut drawn).contains("something is missing"), "the first page is whole");
    host::click(&mut drawn, &format!("pdf-cut-known-{KEY}"));
    assert!(!host::words(&mut drawn).contains("its end is missing"));
    focus(&mut drawn);
    press(&mut drawn, Key::End, Mods::NONE);
    read(&mut drawn);
    let words = host::words(&mut drawn);
    assert!(words.contains("The file is damaged, so something is missing on this page"), "{words}");
    assert!(!words.contains("too much to draw"), "{words}");
}

#[test]
fn only_what_is_lost_is_called_damaged() {
    let whole = samples::long(3);
    let behind = |more: &[u8]| [&whole[..], more].concat();
    let page = "<html><p>This obj is about nothing</p></html>\n".repeat(90);
    let later = "9 0 obj\n<< /Type /Font >>\nendobj\n".repeat(90);
    let good = [0x78, 0x9c, 0x03, 0, 0, 0, 0, 1];
    let garbage: Vec<u8> = (0..500_u32).map(|at| (at * 7919 % 251) as u8).collect();
    let commands = b"0 0 9 9 re f\n1 0 0 rg\n5 5 100 30 re f\n".repeat(50);
    let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut packer, &commands).unwrap();
    let packed = packer.finish().unwrap();
    let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut packer, &commands).unwrap();
    std::io::Write::flush(&mut packer).unwrap();
    // The line behind it is counted too.
    let flushed = [&packer.get_ref()[..], b"\n"].concat();
    let flate = |bytes: &[u8]| samples::contents("C0", &[("/Filter /FlateDecode", bytes)]);
    let (file, here) = ("its end is missing", "something is missing on this page");
    let cases: [(&str, Vec<u8>, Option<&str>); 16] = [
        ("whole", whole.clone(), None),
        ("with zeros behind its end", behind(&[0; 3000]), None),
        ("with a web page behind its end", behind(page.as_bytes()), None),
        ("cut in a later version", behind(later.as_bytes()), Some(file)),
        ("without content", samples::contents("null", &[]), None),
        ("with one content and nothing", samples::contents("[C0 null]", &[("", b"0 0 9 9 re f")]), None),
        ("with an empty content that is packed", flate(&good), None),
        ("with a content that isn't there", samples::contents("99 0 R", &[]), Some(here)),
        ("with one of two that isn't there", samples::contents("[C0 99 0 R]", &[("", b"0 0 9 9 re f")]), Some(here)),
        ("with nothing that is packed", flate(b""), None),
        ("without an end, but complete", flate(&flushed), None),
        ("with garbage", flate(&garbage), Some(here)),
        ("with a content that is packed", flate(&packed), None),
        ("without the sum behind it", flate(&packed[..packed.len() - 4]), None),
        ("with one that breaks off", flate(&packed[..packed.len() / 2]), Some(here)),
        (
            "with garbage as one of two",
            samples::contents("[C0 C1]", &[("", b"0 0 9 9 re f"), ("/Filter /FlateDecode", &garbage)]),
            Some(here),
        ),
    ];
    for (what, bytes, says) in cases {
        let mut drawn = shown(bytes);
        read(&mut drawn);
        let words = host::words(&mut drawn);
        for missing in [file, here] {
            assert_eq!(words.contains(missing), says == Some(missing), "{what}: {words}");
        }
    }
}

#[test]
fn a_click_while_the_search_opens_works_and_then_all_is_still() {
    for less in [false, true] {
        let mut drawn = shown(samples::long(8));
        drawn.set_system_reduced_motion(less);
        host::click(&mut drawn, &format!("pdf-find-{KEY}"));
        frames(&mut drawn, 3);
        host::click(&mut drawn, &format!("pdf-find-{KEY}"));
        assert!(!pdf_of(&drawn).finding, "it closes again halfway, with less motion: {less}");
        // The scroll bars fade a moment after the last movement.
        let started = std::time::Instant::now();
        let mut still = 0;
        while still < 60 {
            assert!(started.elapsed() < Duration::from_secs(20), "it comes to rest, with less motion: {less}");
            still = if drawn.frame(FRAME) { 0 } else { still + 1 };
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Rune fades out what is gone, so pages that it takes for new ones would be there twice for a moment.
#[test]
fn the_pages_stay_the_same_when_the_search_opens() {
    let mut drawn = shown(samples::long(8));
    let pages = |drawn: &mut Drawn| {
        let tree = drawn.accessibility_tree();
        let page = tree.nodes.iter().find(|(_, node)| node.label() == Some("Page 1"));
        page.expect("the first page is there").0
    };
    let before = pages(&mut drawn);
    host::click(&mut drawn, &format!("pdf-find-{KEY}"));
    frames(&mut drawn, 2);
    assert_eq!(pages(&mut drawn), before);
}

#[test]
fn nothing_happens_to_a_pdf_that_was_just_closed() {
    let mut drawn = shown(samples::long(2));
    // The window still shows it when the next clicks and keys come.
    drawn.state.part = None;
    drawn.pointer_down(400.0, 500.0);
    drawn.pointer_move(420.0, 500.0);
    drawn.pointer_up(420.0, 500.0);
    drawn.wheel_xy(400.0, 500.0, 0.0, -100.0);
    press(&mut drawn, Key::Down, Mods::NONE);
    command(&mut drawn, 'f');
    assert!(drawn.state.done.is_empty());
}

/// Draws a frame after `act`, and returns how long the window stood still for both.
fn stands(drawn: &mut Drawn, act: impl FnOnce(&mut Drawn)) -> Duration {
    let started = std::time::Instant::now();
    act(drawn);
    drawn.frame(FRAME);
    started.elapsed()
}

/// Reading or drawing one of the pages below takes seconds. On the thread of the window it would show here.
const STILL: Duration = Duration::from_millis(250);

/// They open or say why not, and the window goes on whatever is done with their pages, also when they are closed.
#[test]
fn a_file_made_to_do_harm_does_none() {
    for (what, bytes, ends) in samples::hostile() {
        let mut drawn = shown(bytes);
        let open = matches!(pdf_of(&drawn).content, Content::Open(_));
        let mut longest = Duration::ZERO;
        if open {
            click_at(&mut drawn, (400.0, 500.0));
            let center = (400.0, 500.0);
            let acts: [&dyn Fn(&mut Drawn); 7] = [
                &|drawn| press(drawn, Key::End, Mods::NONE),
                &|drawn| drawn.pointer_move(center.0, center.1),
                &|drawn| click_at(drawn, center),
                &|drawn| host::click(drawn, &format!("pdf-larger-{KEY}")),
                &|drawn| command(drawn, 'f'),
                &|drawn| press(drawn, Key::Text("a".into()), Mods::NONE),
                &|drawn| press(drawn, Key::Enter, Mods::NONE),
            ];
            for act in acts {
                longest = longest.max(stands(&mut drawn, act));
                for _ in 0..10 {
                    longest = longest.max(stands(&mut drawn, |_| {}));
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            until(&mut drawn, what, |drawn| !viewer(drawn).is_busy());
        }
        let ended = if !open {
            if matches!(pdf_of(&drawn).content, Content::Ended(_)) {
                host::click(&mut drawn, &format!("pdf-again-{KEY}"));
                assert!(matches!(pdf_of(&drawn).content, Content::Opening(_)), "{what} is tried again");
            }
            Ends::Refused
        } else if !viewer(&drawn).trouble().is_empty() {
            // The other pages are there, and so is the way to try it again.
            let last = viewer(&drawn).pages() - 1;
            assert_eq!(viewer(&drawn).trouble().keys().copied().collect::<Vec<_>>(), [last], "{what}");
            assert!(drawn.find(&format!("pdf-again-{last}-pdf-pages-{KEY}")).is_some(), "{what}");
            Ends::Without
        } else if host::words(&mut drawn).contains("too much to draw") {
            Ends::Noted
        } else {
            Ends::Shown
        };
        let either = ends == Ends::Either && matches!(ended, Ends::Noted | Ends::Without);
        assert!(either || ended == ends, "{what}: {ended:?}");
        longest = longest.max(stands(&mut drawn, |drawn| drawn.update(|s, _| s.part = None)));
        assert!(longest < STILL, "{what}: the window stood still for {longest:?}");
    }
}

/// Whether the process with this number is there.
#[cfg(target_os = "linux")]
fn is_there(process: u32) -> bool {
    assert_ne!(process, 0, "it was started");
    std::path::Path::new(&format!("/proc/{process}")).exists()
}

#[cfg(target_os = "linux")]
#[test]
fn closing_a_document_ends_its_process_whatever_it_does() {
    let mut drawn = shown(samples::map());
    let process = viewer(&drawn).process();
    assert!(is_there(process));
    press_end(&mut drawn);
    // In the middle of drawing the map.
    let stood = stands(&mut drawn, |drawn| drawn.update(|s, _| s.part = None));
    assert!(stood < STILL, "the window stood still for {stood:?}");
    let started = std::time::Instant::now();
    while is_there(process) {
        assert!(started.elapsed() < Duration::from_secs(5), "it ends");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_that_ends_is_started_again_and_blames_nobody_at_first() {
    let mut drawn = shown(samples::long(12));
    read(&mut drawn);
    let first = viewer(&drawn).process();
    let kill = |process: u32| {
        assert!(std::process::Command::new("kill").args(["-9", &process.to_string()]).status().unwrap().success());
    };
    kill(first);
    until(&mut drawn, "another one is there", |drawn| viewer(drawn).process() != first);
    press_end(&mut drawn);
    until(&mut drawn, "it draws the last page", |drawn| !viewer(drawn).is_busy() && viewer(drawn).drawn() > 0);
    assert!(viewer(&drawn).trouble().is_empty());
}

fn press_end(drawn: &mut Drawn) {
    focus(drawn);
    press(drawn, Key::End, Mods::NONE);
}

#[test]
fn a_page_can_be_tried_again() {
    let hostile = samples::hostile();
    let (_, bytes, _) = hostile.into_iter().find(|(what, ..)| what.starts_with("empty forms")).unwrap();
    let mut drawn = shown(bytes);
    press_end(&mut drawn);
    until(&mut drawn, "the page is given up", |drawn| !viewer(drawn).trouble().is_empty());
    assert!(host::words(&mut drawn).contains("This page takes too long."));
    let last = viewer(&drawn).pages() - 1;
    host::click(&mut drawn, &format!("pdf-again-{last}-pdf-pages-{KEY}"));
    assert!(viewer(&drawn).trouble().is_empty(), "it is tried");
    assert!(viewer(&drawn).is_careful(), "with one job at a time");
    until(&mut drawn, "it is given up again", |drawn| !viewer(drawn).trouble().is_empty());
}

/// At every place where the view may rest. What it asks for and what it keeps must fit together, or it draws forever.
#[test]
fn a_document_that_rests_asks_for_nothing_and_keeps_little() {
    let mut drawn = shown(samples::long(300));
    for place in 0..24 {
        drawn.wheel_xy(400.0, 500.0, 0.0, -137.0 * (place * 7 % 24 + 1) as f32);
        until(&mut drawn, "everything is there", |drawn| !viewer(drawn).is_busy());
        let (bytes, read, asked) = viewer(&drawn).keeps();
        assert!(bytes < 64 << 20, "at place {place} it keeps {} MiB", bytes >> 20);
        assert!(read <= 3, "at place {place} it keeps the links of {read} pages");
        frames(&mut drawn, 30);
        assert_eq!(viewer(&drawn).keeps().2, asked, "at place {place} it asked again");
    }
}

#[test]
fn a_document_that_nobody_sees_does_nothing() {
    let mut pdf = Pdf::new("ses_first", KEY, Copies::default().keeper(), std::sync::Arc::new(|| {}));
    pdf.read(Ok(samples::long(40)));
    pdf.settle(SIZE, 1.0);
    pdf.is_seen(false);
    let viewer = pdf.viewer_mut().unwrap();
    let asked = viewer.keeps().2;
    viewer.go_to(30);
    viewer.zoom_in();
    assert_eq!(viewer.keeps().2, asked);
    assert!(!viewer.is_busy());
    pdf.is_seen(true);
    assert!(pdf.viewer_mut().unwrap().is_busy(), "and then it catches up");
}

#[test]
fn the_search_finds_letters_with_strokes_and_words_that_are_broken() {
    for words in ["labedz", "łabędź", "LABĘDZ", "lighthouse", "house stands"] {
        let mut drawn = shown(samples::letters(&[]));
        search(&mut drawn, words);
        assert_eq!(viewer(&drawn).matches().1, 1, "{words}");
    }
    let mut drawn = shown(samples::letters(&[]));
    search(&mut drawn, "(.*)[");
    assert_eq!(viewer(&drawn).matches().1, 0, "it is no pattern");
}

#[test]
fn the_search_begins_at_the_page_in_view() {
    let mut drawn = shown(samples::long(40));
    press_end(&mut drawn);
    for _ in 0..12 {
        host::click(&mut drawn, &format!("pdf-before-{KEY}"));
    }
    assert_eq!(viewer(&drawn).page(), 27);
    search(&mut drawn, "beacon");
    until(&mut drawn, "it goes there", |drawn| viewer(drawn).page() == 29);
}

#[test]
fn it_is_plain_where_a_link_leads() {
    let bank = "https://bank.example@evil.example/";
    let links = [
        ("https://bank.example", bank),
        ("Rooms", "../rooms.md"),
        ("Tides", "https://example.org/tides"),
        ("Notes", "file:///etc/passwd"),
        ("More", "//evil.example/share"),
        ("Up", "../../../secrets.md"),
        ("Go", "javascript:alert(1)"),
    ];
    let mut drawn = shown(samples::letters(&links));
    read(&mut drawn);
    let said = host::words(&mut drawn);
    assert!(said.contains("https://bank.example, leads to: evil.example"), "{said}");
    let at = |drawn: &Drawn, nth: usize| on_first_page(drawn, (LINKS.0, LINKS.1 + 30.0 * nth as f32));

    // The address stands there before a click.
    let first = at(&drawn, 0);
    drawn.pointer_move(first.0, first.1);
    frames(&mut drawn, 2);
    assert!(host::words(&mut drawn).lines().any(|line| line == "evil.example"), "{}", host::words(&mut drawn));

    click_at(&mut drawn, first);
    assert!(drawn.state.done.is_empty(), "it asks first");
    host::click(&mut drawn, &format!("pdf-stay-{KEY}"));
    frames(&mut drawn, 60);
    let first = at(&drawn, 0);
    click_at(&mut drawn, first);
    host::click(&mut drawn, &format!("pdf-follow-{KEY}"));
    assert_eq!(drawn.state.done, [Done::Followed(bank.into(), false)]);
    assert!(pdf_of(&drawn).doubt.is_none());

    drawn.state.done.clear();
    frames(&mut drawn, 60);
    let rooms = at(&drawn, 1);
    click_at(&mut drawn, rooms);
    assert_eq!(drawn.state.done, [Done::Followed("../rooms.md".into(), false)]);
    for nth in 3..links.len() {
        drawn.state.done.clear();
        let place = at(&drawn, nth);
        click_at(&mut drawn, place);
        let [Done::Said(words)] = &drawn.state.done[..] else { panic!("{:?}", drawn.state.done) };
        assert!(words.contains("isn't followed"), "{words}");
    }
}

#[test]
fn ctrl_and_a_click_asks_for_the_other_place() {
    let mut drawn = shown(samples::letters(&[("Tides", "https://example.org/tides")]));
    read(&mut drawn);
    let place = on_first_page(&drawn, LINKS);
    let held = Mods { cmd: true, ctrl: !cfg!(target_os = "macos"), ..Mods::NONE };
    drawn.pointer_move(place.0, place.1);
    drawn.physical_input(rune::PhysicalInput::Modifiers(held));
    drawn.pointer_down(place.0, place.1);
    drawn.pointer_up(place.0, place.1);
    drawn.frame(FRAME);
    assert_eq!(drawn.state.done, [Done::Followed("https://example.org/tides".into(), true)]);
}

#[test]
fn a_long_document_scrolls_without_standing_still() {
    let mut drawn = shown(samples::long(1500));
    let mut longest = Duration::ZERO;
    for _ in 0..240 {
        longest = longest.max(stands(&mut drawn, |drawn| drawn.wheel_xy(400.0, 500.0, 0.0, -900.0)));
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(viewer(&drawn).page() > 100, "it scrolled to {}", viewer(&drawn).page());
    assert!(longest < STILL, "the window stood still for {longest:?}");
    until(&mut drawn, "the pages there are drawn", |drawn| viewer(drawn).drawn() > 0);
}

/// The display of the app, with the PDF that it shows in `kept`.
type Display = Stage<Pdfs>;

impl PdfHost for Display {
    fn pdf(&self, key: &str) -> Option<&Pdf> {
        self.part.get(key)
    }
    fn pdf_mut(&mut self, key: &str) -> Option<&mut Pdf> {
        self.part.get_mut(key)
    }
}

/// One whose files have `pages` pages each.
struct Shows {
    key: &'static str,
    session: &'static str,
    folder: &'static str,
    pages: usize,
    version: u64,
    from: &'static str,
}

fn display() -> Runtime<Display> {
    fn waker() -> Waker {
        std::sync::Arc::new(|| {})
    }
    fn of<'a>(s: &'a Display, name: &str) -> &'a str {
        s.kept[name].as_str().unwrap()
    }
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        poll: Some(|s: &mut Display, _, tx| s.part.poll(&waker(), tx)),
        ..AppSpec::new(
            "test",
            SIZE,
            || unreachable!("the state is made below"),
            |s: &Display, _| {
                if !s.kept.contains_key("key") {
                    return rune::col();
                }
                let number = |name: &str| s.kept[name].as_u64().unwrap();
                let bytes = samples::long(number("pages") as usize);
                let (key, session, folder) = (of(s, "key"), of(s, "session"), of(s, "folder"));
                let (path, version, from) = ("docs/report.pdf", number("version"), of(s, "from"));
                let file = crate::File { key, session, folder, path, bytes: &bytes, version, from };
                crate::draw(s, &s.part, file, &waker())
            },
        )
    };
    let stage = Stage::new(Pdfs::default(), Look::dark(), &[], host::Place::Home);
    spec.with_state(stage).headless_runtime(SIZE, Env::new(true, 1.0))
}

/// Shows it, and waits until it is there. No other one may be seen meanwhile.
fn show(drawn: &mut Runtime<Display>, it: &Shows, others: &[usize]) {
    let Shows { key, session, folder, pages, version, from } = *it;
    drawn.update(|s, _| {
        let words = [("key", key), ("session", session), ("folder", folder), ("from", from)];
        s.kept.extend(words.map(|(name, word)| (name.to_owned(), word.into())));
        s.kept.extend([("pages".to_owned(), pages.into()), ("version".to_owned(), version.into())]);
    });
    let started = std::time::Instant::now();
    loop {
        drawn.frame(FRAME);
        let words = host::words(drawn);
        for other in others {
            assert!(!words.contains(&format!("of {other}")), "it shows one of {other} pages and not of {pages}");
        }
        if words.contains(&format!("of {pages}")) {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(15), "it shows {pages} pages");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(drawn.state.part.wanted_nothing(), "it is opened once");
}

#[test]
fn the_display_can_draw_one_whenever_it_has_the_content() {
    let mut drawn = display();
    for (version, pages) in [(0, 7), (1, 9)] {
        let it = Shows { key: "tab", session: "ses", folder: "/one", pages, version, from: "" };
        show(&mut drawn, &it, &[]);
    }
}

/// The tabs of every conversation and the versions of every file are counted from the beginning.
#[test]
fn a_file_of_another_project_is_another_one() {
    // In the first tab, and in the dialog.
    for key in ["file-1-docs/report.pdf-view", "file-over-docs/report.pdf-view"] {
        let mut drawn = display();
        let one = |pages, from| Shows { key, session: "ses_1", folder: "/one", pages, version: 0, from };
        let two = Shows { key, session: "ses_2", folder: "/two", pages: 9, version: 0, from: "a" };
        show(&mut drawn, &one(7, "a"), &[]);
        frames_of(&mut drawn, 60);
        show(&mut drawn, &two, &[]);
        frames_of(&mut drawn, 60);
        show(&mut drawn, &two, &[7]);
        // The first one is still open, and is there at once.
        show(&mut drawn, &one(7, "a"), &[]);
        frames_of(&mut drawn, 60);
        // It was closed, and changed before it was opened again.
        show(&mut drawn, &one(5, "b"), &[9]);
        frames_of(&mut drawn, 60);
        show(&mut drawn, &one(5, "b"), &[7, 9]);
    }
}

fn frames_of(drawn: &mut Runtime<Display>, count: usize) {
    for _ in 0..count {
        drawn.frame(FRAME);
    }
}

#[test]
fn one_that_nobody_sees_is_closed_after_a_while_and_comes_back_at_its_page() {
    fn waker() -> Waker {
        std::sync::Arc::new(|| {})
    }
    let bytes = samples::long(30);
    let stage = || Stage::new(Pdfs::default(), Look::dark(), &[], host::Place::Home);
    let file =
        |key| crate::File { key, session: "ses", folder: "/", path: "a.pdf", bytes: &bytes, version: 0, from: "" };
    let of = |key: &str| crate::key_of(key, "ses", "/", "a.pdf");
    let mut stage = stage();
    let poll = |stage: &mut Stage<Pdfs>, key: &str| {
        stage.part.poll(&waker(), &mut Tx::default());
        if let Some(pdf) = stage.part.get_mut(key) {
            pdf.settle(SIZE, 1.0);
        }
    };
    for key in ["a", "b"] {
        crate::draw(&stage, &stage.part, file(key), &waker());
        poll(&mut stage, &of(key));
    }
    stage.part.get_mut(&of("a")).and_then(Pdf::viewer_mut).unwrap().go_to(20);
    stage.part.get_mut(&of("a")).unwrap().is_seen(false);
    poll(&mut stage, &of("b"));
    assert_eq!(stage.part.count(), 2, "it stays for a while");
    std::thread::sleep(crate::open::UNSEEN);
    poll(&mut stage, &of("b"));
    assert_eq!(stage.part.count(), 1, "b is still seen");
    crate::draw(&stage, &stage.part, file("a"), &waker());
    poll(&mut stage, &of("a"));
    assert_eq!(stage.part.get_mut(&of("a")).and_then(Pdf::viewer_mut).unwrap().page(), 20);
}

#[test]
fn very_many_matches_places_and_links_do_not_hold_the_window_up() {
    // It is about the window, so no page may run out of time, however busy the computer is.
    crate::process::tests::PAGE.set(Duration::from_secs(60));
    let mut drawn = shown(samples::crowded());
    // The whole page is in sight.
    host::click(&mut drawn, &format!("pdf-fit-{KEY}"));
    read(&mut drawn);
    focus(&mut drawn);
    let longest = std::cell::Cell::new(Duration::ZERO);
    let go_on = |drawn: &mut Drawn, act: &dyn Fn(&mut Drawn)| {
        longest.set(longest.get().max(stands(drawn, act)));
        let started = std::time::Instant::now();
        while viewer(drawn).is_busy() || started.elapsed() < Duration::from_millis(300) {
            assert!(started.elapsed() < Duration::from_secs(120), "it ends");
            longest.set(longest.get().max(stands(drawn, |_| {})));
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    go_on(&mut drawn, &|drawn| command(drawn, 'a'));
    until(&mut drawn, "all is selected", |drawn| viewer(drawn).is_selected());
    go_on(&mut drawn, &|drawn| command(drawn, 'f'));
    go_on(&mut drawn, &|drawn| press(drawn, Key::Text("a".into()), Mods::NONE));
    let all = 2 * samples::CROWD;
    assert_eq!(viewer(&drawn).matches(), (Some(0), all));
    assert!(host::words(&mut drawn).contains(&all.to_string()), "the count is shown: {}", host::words(&mut drawn));
    let [matches, selected, links] = viewer(&drawn).knows();
    assert!((1..=2000).contains(&matches), "{matches}");
    assert!((501..=2000).contains(&selected), "{selected}");
    assert!((501..=2000).contains(&links), "{links}");
    // Far from the first ones, and back.
    for (mods, at) in [(Mods::SHIFT, all - 1), (Mods::SHIFT, all - 2), (Mods::NONE, all - 1), (Mods::NONE, 0)] {
        go_on(&mut drawn, &|drawn| press(drawn, Key::Enter, mods));
        assert_eq!(viewer(&drawn).matches().0, Some(at));
        assert!(viewer(&drawn).is_marked(), "match {at}");
    }
    let longest = longest.get();
    assert!(longest < STILL, "the window stood still for {longest:?}");
}

#[test]
fn a_process_that_says_more_than_it_may_does_not_hold_the_window_up() {
    let mut drawn = shown(samples::long(2));
    read(&mut drawn);
    let links = |nth: usize| {
        let (x, y) = ((nth % 200) as f32 * 2.0, (nth / 200) as f32);
        Link { place: [x, y, x + 1.0, y + 1.0], to: To::Next, words: String::new() }
    };
    let longest = stands(&mut drawn, |drawn| {
        let links = (0..60_000).map(links).collect();
        drawn.update(|s, _| s.pdf_mut(KEY).and_then(Pdf::viewer_mut).unwrap().lie(0, links));
    });
    let longest = longest.max(stands(&mut drawn, |drawn| drawn.pointer_move(400.0, 500.0)));
    let tree = drawn.accessibility_tree();
    let there =
        tree.nodes.iter().filter(|(_, node)| node.label().is_some_and(|label| label.contains("The next page"))).count();
    assert!((1000..=2010).contains(&there), "{there} of them are drawn");
    assert!(longest < STILL, "the window stood still for {longest:?}");
}

#[test]
fn a_page_that_needs_much_memory_is_drawn_alone() {
    // Only the memory may run out here, however slow the computer is.
    crate::process::tests::PAGE.set(Duration::from_secs(60));
    let mut drawn = shown(samples::heavy());
    host::click(&mut drawn, &format!("pdf-next-{KEY}"));
    host::click(&mut drawn, &format!("pdf-next-{KEY}"));
    // Larger, so that several tiles of it are drawn at once.
    (0..3).for_each(|_| host::click(&mut drawn, &format!("pdf-larger-{KEY}")));
    let started = std::time::Instant::now();
    while viewer(&drawn).is_busy() {
        assert!(started.elapsed() < Duration::from_secs(150), "it is drawn");
        drawn.frame(FRAME);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(viewer(&drawn).trouble().is_empty(), "{:?}", viewer(&drawn).trouble());
    assert!(viewer(&drawn).drawn() > 1);
    // With fewer processors, fewer tiles are drawn at once.
    if std::thread::available_parallelism().unwrap().get() >= 4 {
        assert!(viewer(&drawn).is_careful(), "it was too much at once, or this says nothing");
    }
}

#[test]
fn a_link_with_a_place_that_can_not_be_costs_only_itself() {
    let links = [("Tides", "https://example.org/tides"), ("Lamps", "https://example.org/lamps")];
    let whole = String::from_utf8(samples::letters(&links)).unwrap();
    let huge = format!("/Rect [70 1{} 400", "0".repeat(60));
    let (before, after) = whole.split_once("/Rect [70 ").expect("it has a link");
    let changed = format!("{before}{huge}{}", after.split_once(" 400").expect("and its place").1);
    let mut drawn = shown(changed.into_bytes());
    read(&mut drawn);
    let left: Vec<_> = viewer(&drawn).links_of(0).iter().map(|link| link.words.clone()).collect();
    assert_eq!(left, ["Lamps"]);
    assert!(viewer(&drawn).trouble().is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn a_system_without_protection_reads_none_and_offers_another_program() {
    use elsewhere::tests::PROGRAM;

    let mut drawn = crate::process::tests::with_other("old kernel", || shown(samples::long(2)));
    assert!(matches!(pdf_of(&drawn).content, Content::Unprotected));
    assert!(host::words(&mut drawn).contains("no Landlock"), "{}", host::words(&mut drawn));

    let mut copies = Copies::default();
    drawn.state.pdf_mut(KEY).unwrap().copies = copies.keeper();
    // Nothing opens it, and the user hears that.
    let open = |drawn: &mut Drawn, program: &str| {
        PROGRAM.set(program.into());
        host::click(drawn, &format!("pdf-elsewhere-{KEY}"));
        until(drawn, "it is tried", |drawn| pdf_of(drawn).elsewhere.is_none());
        host::words(drawn).contains("No program opened it")
    };
    assert!(open(&mut drawn, "false"));

    // A program that says what it got. The project of the scenes isn't on this computer, so it is a copy.
    let program = std::env::temp_dir().join(format!("pdf-program-{}", std::process::id()));
    let said = program.with_extension("said");
    std::fs::write(&program, "#!/bin/sh\necho \"$1\" > \"$0.said\"\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    assert!(!open(&mut drawn, program.to_str().unwrap()), "and it isn't said any more");
    let file = std::path::PathBuf::from(std::fs::read_to_string(&said).unwrap().trim());
    std::fs::remove_file(&program).unwrap();
    std::fs::remove_file(&said).unwrap();
    let folder = file.parent().unwrap().to_owned();
    let mode = std::os::unix::fs::PermissionsExt::mode(&folder.metadata().unwrap().permissions());
    assert_eq!((file.file_name().unwrap(), mode & 0o777), ("handbook.pdf".as_ref(), 0o700));
    assert_eq!(std::fs::read(&file).unwrap(), samples::long(2));

    // It stays when the document is closed, and goes with the window.
    drawn.update(|s, _| s.part = None);
    assert!(file.exists());
    copies.clear();
    assert!(!folder.exists());
}
