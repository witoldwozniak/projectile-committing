//! Used like a person would, without a window.

use std::time::Duration;

use super::samples::{Ends, LAUNCH_LINK, PAGE_LINK, WEB_LINK};
use super::scenes::{KEY, SIZE, Window, draw, window};
use super::*;
use crate::Pdfs;
use host::{Done, Stage};
use rune::{AppSpec, Env, Key, KeyEvent, Mods, Runtime};

const FRAME: f64 = 1.0 / 60.0;

type Drawn = Runtime<Window>;

/// A window that shows `bytes`, and polls as the app does.
fn shown(bytes: Vec<u8>) -> Drawn {
    let mut pdf = Pdf::new("ses_first", KEY, std::sync::Arc::new(|| {}));
    pdf.read(Ok(bytes));
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        poll: Some(|s: &mut Window, _, tx| s.pdf_mut(KEY).is_some_and(|pdf| pdf.poll(tx))),
        ..AppSpec::new("test", SIZE, || unreachable!("the state is made below"), draw)
    };
    let mut drawn = spec.with_state(window(Look::dark(), pdf)).headless_runtime(SIZE, Env::new(true, 1.0));
    until(&mut drawn, "it is open", |drawn| !matches!(pdf_of(drawn).content, Content::Opening));
    drawn
}

fn pdf_of(drawn: &Drawn) -> &Pdf {
    drawn.state.pdf(KEY).expect("it is still open")
}

fn viewer(drawn: &Drawn) -> &Viewer {
    match &pdf_of(drawn).content {
        Content::Open { viewer, .. } => viewer,
        Content::Broken(why) => panic!("{why}"),
        Content::Opening => panic!("it is still opening"),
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
    until(drawn, "the pages are read", |drawn| viewer(drawn).is_read());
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
    let cases: [(&str, Vec<u8>, &str); 4] = [
        ("nothing", Vec::new(), "It isn't a PDF, or it is damaged"),
        ("other bytes", b"<html>404 Not Found</html>".to_vec(), "It isn't a PDF, or it is damaged"),
        ("only its beginning", whole[..600].to_vec(), "There is no whole page in it"),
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
        until(&mut drawn, "the whole file is there", |drawn| matches!(pdf_of(drawn).content, Content::Open { .. }));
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
        let mut pdf = Pdf::new("ses_first", KEY, std::sync::Arc::new(|| {}));
        pdf.read(Ok(bytes));
        pdf.settle(SIZE, 1.0);
        match &mut pdf.content {
            Content::Open { viewer, .. } => {
                opened += 1;
                viewer.search("lamp");
                viewer.wait_search();
                viewer.go_to(usize::MAX);
                pdf.settle(SIZE, 1.0);
            }
            Content::Broken(why) => {
                refused += 1;
                assert!(!why.is_empty());
            }
            Content::Opening => panic!("case {case} is still opening"),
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
    drawn.frame(FRAME);
    assert_eq!(viewer(&drawn).selected().as_deref(), Some("The keeper's handbook"));
    command(&mut drawn, 'c');
    let started = std::time::Instant::now();
    let copied = loop {
        assert!(started.elapsed() < Duration::from_secs(30), "it is copied in time");
        drawn.frame(FRAME);
        if let Some(copied) = drawn.take_copy_request() {
            break copied;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    assert_eq!(copied.content().text(), "The keeper's handbook");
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

/// The most memory that this process ever had, in MiB.
#[cfg(target_os = "linux")]
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:")).unwrap();
    line.trim().trim_end_matches(" kB").parse::<usize>().unwrap() / 1024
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

/// They open or say why not, and the window goes on whatever is done with their pages.
#[test]
fn a_file_made_to_do_harm_does_none() {
    for (what, bytes, ends) in samples::hostile() {
        let mut drawn = shown(bytes);
        let open = matches!(pdf_of(&drawn).content, Content::Open { .. });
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
            until(&mut drawn, "its last page is read", |drawn| viewer(drawn).is_read());
            until(&mut drawn, "the search ends", |drawn| !viewer(drawn).searching());
            longest = longest.max(stands(&mut drawn, |drawn| click_at(drawn, center)));
            let viewer = drawn.state.pdf_mut(KEY).and_then(Pdf::viewer_mut).expect("it is open");
            assert!(viewer.wait(Duration::from_secs(30)), "{what} is drawn in time");
            host::click(&mut drawn, &format!("pdf-smaller-{KEY}"));
        }
        let noted = host::words(&mut drawn).contains("too much to draw");
        let ended = if !open {
            Ends::Refused
        } else if noted {
            Ends::Noted
        } else {
            Ends::Shown
        };
        assert_eq!(ended, ends, "{what}");
        assert!(longest < STILL, "{what}: the window stood still for {longest:?}");
        #[cfg(target_os = "linux")]
        assert!(peak() < 3072, "{what}: {} MiB", peak());
    }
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

#[test]
fn the_display_can_draw_one_whenever_it_has_the_content() {
    type Display = Stage<Pdfs>;
    impl PdfHost for Display {
        fn pdf(&self, key: &str) -> Option<&Pdf> {
            self.part.get(key)
        }
        fn pdf_mut(&mut self, key: &str) -> Option<&mut Pdf> {
            self.part.get_mut(key)
        }
    }
    fn waker() -> Waker {
        std::sync::Arc::new(|| {})
    }
    fn pages(s: &Display) -> usize {
        s.kept["pages"].as_u64().unwrap() as usize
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
                let bytes = samples::long(pages(s));
                let (key, version) = ("tab", pages(s) as u64);
                crate::draw(
                    s,
                    &s.part,
                    crate::File { key, session: "ses", path: "a.pdf", bytes: &bytes, version },
                    &waker(),
                )
            },
        )
    };
    let mut stage = Stage::new(Pdfs::default(), Look::dark(), &[], host::Place::Home);
    stage.kept.insert("pages".into(), 7.into());
    let mut drawn = spec.with_state(stage).headless_runtime(SIZE, Env::new(true, 1.0));
    for pages in [7, 9] {
        drawn.update(|s, _| drop(s.kept.insert("pages".into(), pages.into())));
        let started = std::time::Instant::now();
        while !host::words(&mut drawn).contains(&format!("of {pages}")) {
            assert!(started.elapsed() < Duration::from_secs(15), "it shows {pages} pages");
            drawn.frame(FRAME);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(drawn.state.part.wanted_nothing(), "it is opened once");
    }
}
