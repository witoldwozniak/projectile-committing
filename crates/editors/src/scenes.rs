use host::{Place, Scene, Stage};
use look::Look;
use rune::{Cx, El, Tx};
use types::recordings::{self, LIGHTHOUSE_COORDINATOR};
use types::{Attachment, Command, Update};

use super::*;

type Window = Stage<State>;

impl EditorsHost for Window {
    fn editors(&self) -> &State {
        &self.part
    }
    fn editors_mut(&mut self) -> &mut State {
        &mut self.part
    }
    fn waker(&self) -> types::agents::Waker {
        std::sync::Arc::new(|| ())
    }
    // One of its own, for a test that puts something there first.
    fn has_clipboard(&self) -> bool {
        self.kept.contains_key("clipboard")
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn copy(&mut self, clip: Clip, _: &mut Tx) {
        let mut kept = json!(clip);
        kept["mark"] = json!(clip.mark);
        self.kept.insert("clipboard".into(), kept);
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn paste(&mut self, place: (String, String), _: &mut Tx) {
        let kept = &self.kept["clipboard"];
        let clip: Clip = serde_json::from_value(kept.clone()).expect("only `copy` and a test put it there");
        let clip = Clip { mark: kept["mark"].as_str().unwrap_or_default().to_owned(), ..clip };
        pasted(&self.part, &place, clip);
    }
}

const FOLDER: &str = "/work/lighthouse";
const DOC: &str = "docs/opening.md";
const DOC_TEXT: &str = include_str!("scenes/opening.md");

pub fn scenes() -> Vec<Scene> {
    let size = (740.0, 860.0);
    vec![
        Scene::new("editors/doc", "A document while it is written", size, |look| opened(look, DOC, DOC_TEXT), doc),
        Scene::new("editors/doc-reading", "The same document as it reads", size, reading, doc),
        Scene::new("editors/doc-torn", "The user and an agent changed the same lines", size, torn, doc),
        Scene::new("editors/doc-unsaved", "A document that the disk didn't take", size, unsaved, doc),
        Scene::new("editors/shut", "A whiteboard that can't be changed without a loss", (740.0, 300.0), shut, board),
        Scene::new("editors/page", "The place for an editor that runs in a browser", (740.0, 300.0), page, board),
        Scene::new("editors/words", "What was open in a page when the app crashed", (740.0, 300.0), words_left, board),
        Scene::new("editors/doc-lines", "Lines that an agent named, in the middle of a document", size, named, doc),
        Scene::new("editors/new", "A new document, which goes to the trash unless it is kept", size, fresh, new_doc),
        Scene::new(
            "editors/trashed",
            "New files that went to the trash, and the user doesn't know yet",
            size,
            gone,
            told,
        ),
        Scene::new("editors/trash", "What \"+\" offers, with the temporary files open", (368.0, 860.0), thrown, plus),
    ]
}

/// The window after a crash. Somebody was typing in a cell, and in another file.
fn words_left(look: Look) -> Window {
    let mut stage = page(look);
    copies::take_over(&mut stage, words_of_a_crash()).expect("it can be read");
    words::settle(&mut stage);
    stage
}

fn words_of_a_crash() -> serde_json::Value {
    json!({"words": [
        {"directory": FOLDER, "path": BOARD, "where": "cell B4", "text": "Two lamps for the harbor side, and one spare"},
        {"directory": FOLDER, "path": "other.sheet.json", "where": "cell A1", "text": "Doors"},
    ]})
}

const NEW: &str = ".projectile/new/Document.md";

fn fresh(look: Look) -> Window {
    opened(look, NEW, "# Harbor lights\n\nWhich lamps go where, before the opening.\n")
}

fn named(look: Look) -> Window {
    let mut stage = opened(look, DOC, DOC_TEXT);
    go_to(&mut stage.part, FOLDER, DOC, (7, 9));
    stage
}

fn new_doc(s: &Window, _: &mut Cx<Window>) -> El {
    view(s, LIGHTHOUSE_COORDINATOR, FOLDER, NEW)
}

fn plus(s: &Window, _: &mut Cx<Window>) -> El {
    let tiles = super::tiles(s, LIGHTHOUSE_COORDINATOR, FOLDER, true).into_iter().map(|tile| tile.w(168.0));
    let tiles = rune::row().w_full().flex_wrap().children(tiles);
    let trash = super::trash(s, LIGHTHOUSE_COORDINATOR, FOLDER);
    rune::col().w_full().max_w(368.0).padding(look::space::L).child(tiles).children(trash)
}

/// The answer of the display's plugin about a trash with `files`: an id, a name, and how many days are left.
fn trash_of(files: &[(&str, &str, Option<i64>)], now: types::Time) -> serde_json::Value {
    let day = 24 * 60 * 60 * 1000;
    let files = files.iter().map(|(id, name, days)| {
        let mut file = json!({"id": id, "path": format!(".projectile/new/{name}")});
        days.iter().for_each(|days| file["until"] = json!(now + days * day));
        file
    });
    json!({"folder": format!("{FOLDER}/.projectile/trash"), "days": 7, "files": files.collect::<Vec<_>>(),
        "new": [{"path": NEW}, {"path": ".projectile/new/Rooms.md", "linked": "the issue \"Paint the rooms\""}]})
}

fn gone(look: Look) -> Window {
    let mut stage = opened(look, DOC, DOC_TEXT);
    let files = [("a", "Lamps.sheet.json", None), ("b", "Document 2.md", None), ("c", "Old.md", Some(3))];
    let answer = trash_of(&files, stage.now);
    answers(&mut stage, Ok(answer));
    stage
}

fn told(s: &Window, cx: &mut Cx<Window>) -> El {
    let doc = rune::col().w_full().h(0.0).grow(1.0).min_h(0.0).child(doc(s, cx));
    rune::col().w_full().h_full().child(doc).children(notice(s, LIGHTHOUSE_COORDINATOR, FOLDER))
}

fn thrown(look: Look) -> Window {
    let stage = opened(look, DOC, DOC_TEXT);
    let files =
        [("a", "Lamps.sheet.json", Some(7)), ("b", "Document 2.md", Some(3)), ("c", "Whiteboard.excalidraw", Some(1))];
    let answer = trash_of(&files, stage.now);
    let mut stage = stage;
    poll(&mut stage, &mut Tx::default());
    answers(&mut stage, Ok(answer.clone()));
    let mut drawn = host::draw(stage, (740.0, 860.0), plus);
    host::click(&mut drawn, "trash");
    let mut stage = drawn.state;
    answers(&mut stage, Ok(answer));
    stage
}

/// The display's plugin answers what it was asked last.
fn answers(s: &mut Window, answer: Result<serde_json::Value, types::agents::DisplayRefusal>) {
    let last = s.done.iter().rposition(|done| matches!(done, host::Done::Sent(Command::Display { .. })));
    let ticket = Some(types::Ticket(last.expect("the plugin was asked") as u64 + 1));
    let update = Update::Display { ticket, session: LIGHTHOUSE_COORDINATOR.into(), answer };
    hear(s, &update, &mut Tx::default());
}

fn doc(s: &Window, _: &mut Cx<Window>) -> El {
    view(s, LIGHTHOUSE_COORDINATOR, FOLDER, DOC)
}

fn unsaved(look: Look) -> Window {
    let mut stage = opened(look, DOC, DOC_TEXT);
    let place = (FOLDER.to_owned(), DOC.to_owned());
    docs::replace(&mut stage.part.docs.get_mut(&place).expect("it was opened").edit, 0..0, "Draft\n\n");
    docs::wrote(&mut stage, &place, &mut Tx::default());
    stage.clock = 60.0;
    poll(&mut stage, &mut Tx::default());
    let ticket = types::Ticket(stage.done.len() as u64);
    let why = types::Refusal::Failed("the disk is full".into());
    hear(&mut stage, &Update::Refused { ticket, why }, &mut Tx::default());
    stage
}

const BOARD: &str = "docs/rooms.excalidraw";

fn board(s: &Window, _: &mut Cx<Window>) -> El {
    view(s, LIGHTHOUSE_COORDINATOR, FOLDER, BOARD)
}

fn shut(look: Look) -> Window {
    opened(look, BOARD, r#"{"type": "excalidraw", "elements": [{"type": "rectangle"}]}"#)
}

fn page(look: Look) -> Window {
    opened(look, BOARD, r#"{"type": "excalidraw", "elements": []}"#)
}

/// A window with one file open, which has `text`.
fn opened(look: Look, path: &str, text: &str) -> Window {
    let place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    let mut stage = Stage::new(State::default(), look, &recordings::lighthouse(), place);
    open(&mut stage, FOLDER, path, &mut Tx::default());
    arrives(&mut stage, text);
    stage
}

/// Answers the last question with a file that has `text`.
fn arrives(s: &mut Window, text: &str) {
    let last = s.done.iter().rposition(|done| matches!(done, host::Done::Sent(Command::Read { .. })));
    let ticket = types::Ticket(last.expect("a file was read") as u64 + 1);
    let data = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, text);
    let file = Attachment { data: Some(data), ..Attachment::default() };
    hear(s, &Update::File { ticket, file, version: text.len().to_string() }, &mut Tx::default());
}

fn reading(look: Look) -> Window {
    let mut stage = opened(look, DOC, DOC_TEXT);
    stage.part.docs.values_mut().for_each(docs::Doc::read);
    stage
}

fn torn(look: Look) -> Window {
    let mut stage = opened(look, DOC, DOC_TEXT);
    let place = (FOLDER.to_owned(), DOC.to_owned());
    let day = DOC_TEXT.find("Saturday").expect("the text names a day");
    docs::replace(&mut stage.part.docs.get_mut(&place).expect("it was opened").edit, day..day + 8, "Sunday");
    docs::wrote(&mut stage, &place, &mut Tx::default());
    let changed = Update::FileChanged { directory: FOLDER.into(), path: DOC.into() };
    hear(&mut stage, &changed, &mut Tx::default());
    arrives(&mut stage, &DOC_TEXT.replace("Saturday", "Friday"));
    stage
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    use rune::{Key, KeyEvent, Mods, Runtime};

    use super::*;

    const SIZE: (f32, f32) = (740.0, 860.0);

    fn on(what: &str) -> String {
        format!("doc-{what}-{FOLDER}/{DOC}")
    }

    fn text(drawn: &Runtime<Window>) -> &str {
        drawn.state.part.file(FOLDER, DOC).unwrap().text()
    }

    fn press(drawn: &mut Runtime<Window>, key: Key, cmd: bool) {
        drawn.key(KeyEvent { key, mods: Mods { cmd, ctrl: cmd, ..Mods::NONE } });
        drawn.frame(1.0 / 60.0);
    }

    fn written(s: &Window) -> Vec<(&str, Option<&str>)> {
        let writes = s.done.iter().filter_map(|done| match done {
            host::Done::Sent(Command::Write { text, from, .. }) => Some((&**text, from.as_deref())),
            _ => None,
        });
        writes.collect()
    }

    #[test]
    fn a_document_is_written_formatted_and_saved() {
        let mut drawn = host::draw(opened(Look::dark(), DOC, "one\n"), SIZE, doc);
        host::click(&mut drawn, &on("text"));
        press(&mut drawn, Key::End, true);
        for letter in ["ż", "x"] {
            press(&mut drawn, Key::Text(letter.into()), false);
        }
        press(&mut drawn, Key::Text("b".into()), true);
        assert_eq!(text(&drawn), "one\n**żx**");
        press(&mut drawn, Key::Enter, false);
        assert!(text(&drawn).ends_with("\n**"), "{:?}", text(&drawn));
        assert!(written(&drawn.state).is_empty(), "not for every key");
        press(&mut drawn, Key::Text("s".into()), true);
        let all = text(&drawn).to_owned();
        assert_eq!(written(&drawn.state), [(&*all, Some("4"))]);
    }

    #[test]
    fn a_picture_that_is_pasted_into_a_document_doesn_t_vanish_without_a_word() {
        const PNG: &str =
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, PNG).unwrap();
        let image = rune::ClipboardImage::from_png(png).unwrap();
        for (content, says) in [
            (rune::ClipboardContent::new("").with_image(image.clone()), true),
            // A table from a spreadsheet comes with a picture of it, too.
            (rune::ClipboardContent::new("words").with_image(image), false),
            (rune::ClipboardContent::new("words"), false),
        ] {
            let mut drawn = host::draw(opened(Look::dark(), DOC, "one\n"), SIZE, doc);
            host::click(&mut drawn, &on("text"));
            press(&mut drawn, Key::Command('v'), true);
            for asked in drawn.take_clipboard_read_requests() {
                drawn.complete_clipboard_read(asked.id, content.clone());
            }
            drawn.frame(1.0 / 60.0);
            let said = |done: &host::Done| matches!(done, host::Done::Said(words) if words.contains("picture"));
            assert_eq!(drawn.state.done.iter().any(said), says, "{:?}", drawn.state.done);
        }
    }

    #[test]
    fn a_new_document_has_its_title_selected_and_misses_no_key() {
        let blank = docs::Docs.blank();
        let mut stage = Stage::new(State::default(), Look::dark(), &[], Place::Session("ses_a".into()));
        open(&mut stage, FOLDER, DOC, &mut Tx::default());
        assert_eq!(focus(&mut stage, FOLDER, DOC, &mut Tx::default()), Focus::Later, "it isn't read yet");
        arrives(&mut stage, &blank);
        let mut drawn = host::draw(stage, SIZE, doc);
        drawn.update(|s, tx| {
            assert_eq!(focus(s, FOLDER, DOC, tx), Focus::Has);
            // They were pressed while it was still read.
            for letter in ["H", "a"] {
                let key = KeyEvent { key: Key::Text(letter.into()), mods: Mods::NONE };
                assert!(pressed(s, FOLDER, DOC, &key, tx));
            }
        });
        drawn.frame(1.0 / 60.0);
        press(&mut drawn, Key::Text("r".into()), false);
        assert_eq!(text(&drawn), "# Har\n\n");
        // It isn't new any more, so nothing is selected when the user comes back.
        drawn.update(|s, tx| assert_eq!(focus(s, FOLDER, DOC, tx), Focus::Has));
        drawn.frame(1.0 / 60.0);
        press(&mut drawn, Key::Text("b".into()), false);
        assert_eq!(text(&drawn), "# Harb\n\n");
    }

    #[test]
    fn what_nobody_can_write_in_takes_no_keyboard() {
        let tx = &mut Tx::default();
        assert_eq!(focus(&mut shut(Look::dark()), FOLDER, BOARD, tx), Focus::None);
        assert_eq!(focus(&mut reading(Look::dark()), FOLDER, DOC, tx), Focus::None);
        assert_eq!(focus(&mut page(Look::dark()), FOLDER, BOARD, tx), Focus::Later, "its page isn't there yet");
    }

    #[test]
    fn a_task_is_ticked_where_it_reads() {
        let mut stage = opened(Look::dark(), DOC, "ä\n\n- [ ] one\n- [ ] two\n");
        stage.part.docs.values_mut().for_each(docs::Doc::read);
        let mut drawn = host::draw(stage, SIZE, doc);
        let boxes = drawn.elements().into_iter().filter(|e| e.path.ends_with("/control")).collect::<Vec<_>>();
        let [x, y, width, height] = boxes[1].rect;
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
        assert_eq!(text(&drawn), "ä\n\n- [ ] one\n- [x] two\n");
    }

    #[test]
    fn there_is_nothing_to_take_back_in_a_document_that_was_just_opened() {
        let mut drawn = host::draw(opened(Look::dark(), DOC, "one"), SIZE, doc);
        host::click(&mut drawn, &on("text"));
        press(&mut drawn, Key::Text("z".into()), true);
        assert_eq!(text(&drawn), "one");
        press(&mut drawn, Key::End, true);
        press(&mut drawn, Key::Text("!".into()), false);
        press(&mut drawn, Key::Text("z".into()), true);
        press(&mut drawn, Key::Text("z".into()), true);
        assert_eq!(text(&drawn), "one");
    }

    #[test]
    fn there_is_nothing_to_take_back_in_a_document_that_opens_after_it_was_repaired() {
        let mut stage = Stage::new(State::default(), Look::dark(), &[], Place::Session(LIGHTHOUSE_COORDINATOR.into()));
        open(&mut stage, FOLDER, DOC, &mut Tx::default());
        let last = stage.done.iter().rposition(|done| matches!(done, host::Done::Sent(Command::Read { .. })));
        let ticket = types::Ticket(last.expect("a file was read") as u64 + 1);
        let data = Some(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, [0xff, 0xfe, 0x00]));
        let file = Attachment { data, ..Attachment::default() };
        hear(&mut stage, &Update::File { ticket, file, version: "odd".into() }, &mut Tx::default());
        assert!(matches!(stage.part.file(FOLDER, DOC).unwrap().stands(), Stands::Shut(_)));
        poll(&mut stage, &mut Tx::default());
        let changed = Update::FileChanged { directory: FOLDER.into(), path: DOC.into() };
        hear(&mut stage, &changed, &mut Tx::default());
        poll(&mut stage, &mut Tx::default());
        arrives(&mut stage, "one");
        let mut drawn = host::draw(stage, SIZE, doc);
        host::click(&mut drawn, &on("text"));
        press(&mut drawn, Key::Text("z".into()), true);
        assert_eq!(text(&drawn), "one");
    }

    #[test]
    fn line_ends_stay_as_they_were() {
        for (before, after) in [("a\r\nb\r\n", "a\r\nb\r\nc"), ("a\nb\r\n", "a\nb\r\nc")] {
            let mut drawn = host::draw(opened(Look::dark(), DOC, before), SIZE, doc);
            host::click(&mut drawn, &on("text"));
            press(&mut drawn, Key::End, true);
            press(&mut drawn, Key::Text("c".into()), false);
            assert_eq!(text(&drawn), after);
        }
    }

    #[test]
    fn pasted_lines_of_windows_end_as_the_others_in_the_file() {
        for (before, after) in [("a\r\n", "a\r\nb\r\nc\r\n"), ("a\n", "a\nb\nc\n"), ("", "b\nc\n")] {
            let mut drawn = host::draw(opened(Look::dark(), DOC, before), SIZE, doc);
            host::click(&mut drawn, &on("text"));
            press(&mut drawn, Key::End, true);
            drawn.paste("b\r\nc\r\n");
            drawn.frame(1.0 / 60.0);
            assert_eq!(text(&drawn), after);
        }
    }

    #[test]
    fn what_the_agent_writes_comes_in_while_the_user_writes() {
        let mut drawn = host::draw(opened(Look::dark(), DOC, "one\n\ntwo\n"), SIZE, doc);
        host::click(&mut drawn, &on("text"));
        press(&mut drawn, Key::End, true);
        press(&mut drawn, Key::Text("me".into()), false);
        let changed = Update::FileChanged { directory: FOLDER.into(), path: DOC.into() };
        hear(&mut drawn.state, &changed, &mut Tx::default());
        arrives(&mut drawn.state, "ONE\n\ntwo\n");
        drawn.frame(1.0 / 60.0);
        press(&mut drawn, Key::Text("!".into()), false);
        assert_eq!(text(&drawn), "ONE\n\ntwo\nme!");
        press(&mut drawn, Key::Text("z".into()), true);
        press(&mut drawn, Key::Text("z".into()), true);
        assert!(!text(&drawn).contains('!'));
    }

    #[test]
    fn the_user_picks_when_both_changed_the_same() {
        for (button, day) in [("mine", "Sunday"), ("theirs", "Friday")] {
            let mut drawn = host::draw(torn(Look::dark()), SIZE, doc);
            assert!(host::words(&mut drawn).contains("same lines"));
            assert!(close(&mut drawn.state, FOLDER, DOC, &mut Tx::default()).is_err());
            host::click(&mut drawn, &format!("{button}-{FOLDER}/{DOC}"));
            assert!(text(&drawn).contains(day));
            assert!(drawn.state.part.docs.values().all(|doc| doc.edit.text.contains(day)));
            assert_eq!(written(&drawn.state).len(), usize::from(button == "mine"));
        }
    }

    #[test]
    fn what_can_t_be_opened_isn_t_offered_in_place_of_the_user_s() {
        let mut stage = page(Look::dark());
        let (turn, mine) =
            (stage.part.file(FOLDER, BOARD).unwrap().turn(), r#"{"type": "excalidraw", "elements": [ ]}"#);
        stage.part.file_mut(FOLDER, BOARD).unwrap().change(mine.into(), turn, 0.0);
        hear(&mut stage, &Update::FileChanged { directory: FOLDER.into(), path: BOARD.into() }, &mut Tx::default());
        arrives(&mut stage, r#"{"type": "excali"#);
        let drawn = host::draw(stage, SIZE, board);
        assert!(drawn.find(&format!("mine-{FOLDER}/{BOARD}")).is_some());
        assert!(drawn.find(&format!("theirs-{FOLDER}/{BOARD}")).is_none());
        // Once it is whole it is, and nobody says any more what was wrong with it.
        let mut stage = drawn.state;
        hear(&mut stage, &Update::FileChanged { directory: FOLDER.into(), path: BOARD.into() }, &mut Tx::default());
        arrives(&mut stage, r#"{"type": "excalidraw", "elements": [], "a": 1}"#);
        let mut drawn = host::draw(stage, SIZE, board);
        let offered = drawn.find(&format!("theirs-{FOLDER}/{BOARD}")).is_some();
        let is_open = matches!(drawn.state.part.file(FOLDER, BOARD).unwrap().stands(), Stands::Open);
        assert!(offered || is_open);
        assert!(!host::words(&mut drawn).contains("valid JSON"));
    }

    #[test]
    fn what_wasn_t_saved_can_be_discarded() {
        let mut drawn = host::draw(unsaved(Look::dark()), SIZE, doc);
        assert!(host::words(&mut drawn).contains("the disk is full"));
        assert!(close(&mut drawn.state, FOLDER, DOC, &mut Tx::default()).is_err());
        host::click(&mut drawn, &format!("discard-{FOLDER}/{DOC}"));
        assert_eq!(text(&drawn), DOC_TEXT);
        assert_eq!(close(&mut drawn.state, FOLDER, DOC, &mut Tx::default()), Ok(()));
        assert!(drawn.state.part.file(FOLDER, DOC).is_none());
    }

    #[test]
    fn a_new_one_is_written_at_once() {
        let mut stage = opened(Look::dark(), DOC, "");
        create(&mut stage, FOLDER, "notes/new.md", &mut Tx::default());
        assert_eq!(written(&stage), [(&*docs::Docs.blank(), None)]);
    }

    #[test]
    fn closing_saves_and_a_failure_brings_it_back() {
        let mut stage = opened(Look::dark(), DOC, "one\n");
        stage.part.file_mut(FOLDER, DOC).unwrap().change("two\n".into(), 1, 0.0);
        assert_eq!(close(&mut stage, FOLDER, DOC, &mut Tx::default()), Ok(()));
        assert_eq!(written(&stage), [("two\n", Some("4"))]);
        let ticket = types::Ticket(stage.done.len() as u64);
        let why = types::Refusal::Failed("the disk is full".into());
        hear(&mut stage, &Update::Refused { ticket, why }, &mut Tx::default());
        let [.., host::Done::Said(words), host::Done::Showed(item, _)] = &stage.done[..] else {
            panic!("nothing said")
        };
        assert!(words.contains("the disk is full"));
        assert_eq!(item, &types::Item::File { path: DOC.into(), lines: None });
        assert_eq!(stage.part.file(FOLDER, DOC).unwrap().text(), "two\n");
    }

    #[test]
    fn a_page_is_there_while_its_file_is_open() {
        let mut drawn = host::draw(page(Look::dark()), (740.0, 300.0), board);
        let address = drawn.state.part.address(FOLDER, BOARD).expect("it has a page").to_owned();
        assert!(address.starts_with("http://127.0.0.1:"));
        host::click(&mut drawn, &format!("open-{address}"));
        assert_eq!(drawn.state.done.last(), Some(&host::Done::Followed(address, true)));
        close(&mut drawn.state, FOLDER, BOARD, &mut Tx::default()).unwrap();
        assert_eq!(drawn.state.part.address(FOLDER, BOARD), None);
    }

    #[test]
    fn a_shut_file_says_why_and_has_no_page() {
        let mut drawn = host::draw(shut(Look::dark()), (740.0, 300.0), board);
        assert!(host::words(&mut drawn).contains("has no \"id\""));
        assert_eq!(drawn.state.part.address(FOLDER, BOARD), None);
        assert!(written(&drawn.state).is_empty());
    }

    #[test]
    fn every_editor_opens_its_own_files_by_their_names() {
        for (path, name) in [
            ("a.MD", Some("document")),
            ("a/b.excalidraw", Some("whiteboard")),
            ("c.sheet.json", Some("sheet")),
            ("d.slides.html", Some("presentation")),
            ("d.design.html", Some("design")),
            ("d.blend", Some("3D build")),
            ("c.json", None),
            ("package.json", None),
            ("c.jsonl", Some("table of data")),
            ("d.db", Some("table of data")),
            ("d.html", None),
        ] {
            assert_eq!(editor(path).map(|editor| editor.name()), name, "{path}");
        }
        for (path, name) in [("c.json", Some("table of data")), ("c.sheet.json", None), ("d.csv", None), ("a.rs", None)]
        {
            assert_eq!(also(path).map(|editor| editor.name()), name, "{path}");
        }
        // The others make a new file themselves, with their `Answers`.
        for editor in EDITORS.iter().filter(|editor| editor.answers("a".as_ref()).is_none()) {
            assert_eq!(editor.check(&editor.blank()), Ok(()));
        }
    }

    /// Answers the last write.
    fn taken(s: &mut Window, answer: Result<(), types::Refusal>) {
        let last = s.done.iter().rposition(|done| matches!(done, host::Done::Sent(Command::Write { .. })));
        let ticket = types::Ticket(last.expect("something was written") as u64 + 1);
        let update = match answer {
            Ok(()) => Update::Written { ticket, version: "new".into() },
            Err(why) => Update::Refused { ticket, why },
        };
        if let Update::Refused { .. } = update {
            assert!(shows_itself(&s.part, &update), "the window needn't say it too");
        }
        hear(s, &update, &mut Tx::default());
    }

    fn last_write(s: &Window) -> (&str, &str, Option<&str>) {
        let write = |done: &'_ host::Done| matches!(done, host::Done::Sent(Command::Write { .. }));
        let Some(host::Done::Sent(Command::Write { path, text, from, .. })) = s.done.iter().rfind(|done| write(done))
        else {
            panic!("nothing was written")
        };
        (path, text, from.as_deref())
    }

    #[test]
    fn a_button_makes_a_new_file_that_git_does_not_see_and_shows_it() {
        for editor in EDITORS.iter().filter(|editor| !editor.is_made_by_a_program()) {
            let stage = opened(Look::dark(), DOC, "");
            let plus = |s: &Window, _: &mut Cx<Window>| {
                rune::col().children(tiles(s, LIGHTHOUSE_COORDINATOR, FOLDER, true)).w_full()
            };
            let mut drawn = host::draw(stage, SIZE, plus);
            host::click(&mut drawn, &format!("new-{}", editor.name().replace(' ', "-")));
            let s = &mut drawn.state;
            assert_eq!(last_write(s), (".projectile/new/.gitignore", "*\n", None));
            // The second time, the folder is there already, and so is a file of this name.
            taken(s, Err(types::Refusal::Changed("it is there".into())));
            let first = last_write(s).0.to_owned();
            assert_eq!(crate::editor(&first).map(|one| one.name()), Some(editor.name()), "{first}");
            assert_eq!(last_write(s), (&*first, &*editor.blank(), None));
            taken(s, Err(types::Refusal::Changed("it is there".into())));
            let second = last_write(s).0.to_owned();
            assert_eq!(second, first.replacen('.', "\0", 1).replacen('.', " 2.", 1).replace('\0', "."));
            assert!(!s.done.iter().any(|done| matches!(done, host::Done::Showed(..))), "it isn't there yet");
            taken(s, Ok(()));
            let shown = types::Item::File { path: second, lines: None };
            assert_eq!(s.done.last(), Some(&host::Done::Showed(shown, host::Beside::Tab)));
        }
    }

    #[test]
    fn a_new_file_that_cannot_be_made_says_why() {
        let mut stage = opened(Look::dark(), DOC, "");
        make(&mut stage, LIGHTHOUSE_COORDINATOR, FOLDER, &docs::Docs);
        taken(&mut stage, Err(types::Refusal::Failed("the disk is full".into())));
        let said = host::Done::Said("No new document was made: the disk is full".into());
        assert_eq!(stage.done.last(), Some(&said));
        make(&mut stage, LIGHTHOUSE_COORDINATOR, FOLDER, &docs::Docs);
        hear(&mut stage, &Update::Connected, &mut Tx::default());
        assert!(stage.done.iter().any(|done| matches!(done, host::Done::Said(words) if words.contains("broke"))));
        assert!(stage.part.new.is_empty());
    }

    #[test]
    fn a_window_that_closes_saves_at_once_and_keeps_the_rest_for_the_next_one() {
        let mut stage = opened(Look::dark(), DOC, "one\n");
        assert_eq!(to_keep(&stage.part), None, "what an earlier window left wasn't taken in yet");
        restore(&mut stage, &mut Tx::default());
        assert!(saving(&stage.part).is_empty());
        stage.part.file_mut(FOLDER, DOC).unwrap().change("one\ntwo\n".into(), 1, 0.0);
        assert_eq!(saving(&stage.part), [DOC]);
        assert!(written(&stage).is_empty());
        quit(&mut stage, &mut Tx::default());
        assert_eq!(written(&stage), [("one\ntwo\n", Some("4"))]);
        let kept = to_keep(&stage.part).unwrap();
        taken(&mut stage, Ok(()));
        assert_eq!((saving(&stage.part), to_keep(&stage.part)), (Vec::new(), Some(json!([]))));

        // The answer never came: the next window has it, and forgets it once it is saved.
        let place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
        let mut next = Stage::new(State::default(), Look::dark(), &recordings::lighthouse(), place);
        next.kept.insert(UNSAVED.into(), kept.clone());
        restore(&mut next, &mut Tx::default());
        assert_eq!(to_keep(&next.part), Some(kept), "nothing is saved yet");
        arrives(&mut next, "zero\none\n");
        assert_eq!(written(&next).last(), Some(&("zero\none\ntwo\n", Some("9"))));
        taken(&mut next, Ok(()));
        assert_eq!(next.kept[UNSAVED], json!([]));
    }

    #[test]
    fn what_was_open_in_a_page_stands_above_its_file_until_the_user_forgets_it() {
        let names = |stage: &mut Window| {
            copies::changed(&mut stage.part).into_iter().map(|(name, make)| (name, make.is_some())).collect::<Vec<_>>()
        };
        let mut stage = words_left(Look::dark());
        let says = |done: &host::Done| matches!(done, host::Done::Said(words) if words.contains("other.sheet.json"));
        assert!(stage.done.iter().any(says), "{:?}", stage.done);
        copies::take_over(&mut stage, words_of_a_crash()).unwrap();
        assert_eq!(names(&mut stage), [("found".to_owned(), true)], "a crash of this window loses nothing either");
        assert_eq!(words::to_keep(&stage.part).as_array().unwrap().len(), 2, "each is there once");
        let mut drawn = host::draw(stage, (740.0, 300.0), board);
        let shown = host::words(&mut drawn);
        assert!(
            shown.contains("This was open in cell B4") && shown.contains("Two lamps for the harbor side"),
            "{shown}"
        );
        assert!(!shown.contains("Doors"), "that is of another file");
        // The other file isn't open, and may even be gone. "+" lists it.
        assert_eq!(words::left(&drawn.state.part, FOLDER), ["other.sheet.json"]);
        host::click(&mut drawn, &format!("words-forget-{BOARD}"));
        assert!(!host::words(&mut drawn).contains("This was open"));
        let kept = words::to_keep(&drawn.state.part);
        assert_eq!(kept.as_array().unwrap().len(), 1);

        // The next window gets it from one that closed, too.
        let place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
        let next = |kept| {
            let mut next = Stage::new(State::default(), Look::dark(), &recordings::lighthouse(), place.clone());
            next.kept.insert(words::OPEN.into(), kept);
            restore(&mut next, &mut Tx::default());
            next
        };
        let mut second = next(kept.clone());
        assert_eq!(words::to_keep(&second.part), kept);
        copies::written(&mut second);
        assert_eq!(second.kept[words::OPEN], json!([]), "this window has a copy");
        let odd = next(json!("odd"));
        assert_eq!((to_keep(&odd.part), &odd.kept[words::OPEN]), (None, &json!("odd")), "what can't be read stays");
    }

    /// Somebody types "lamp" in a file that has `before`, and the window crashes. Then the file has `after`.
    #[test]
    fn words_that_were_taken_in_just_before_a_crash_are_not_called_open() {
        let folder = std::env::temp_dir().join(format!("projectile-words-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let place = (folder.to_string_lossy().into_owned(), "a.csv".to_owned());
        let says = |typed: &str, before: &str, after: &str| {
            std::fs::write(folder.join("a.csv"), before).unwrap();
            let words = words::Words { place: "row 1".into(), text: typed.into() };
            let copy = json!({"words": [words::Found::new(&place, words, None).with_disk()]});
            std::fs::write(folder.join("a.csv"), after).unwrap();
            let mut next = page(Look::dark());
            copies::take_over(&mut next, copy).unwrap();
            restore(&mut next, &mut Tx::default());
            let said = next.done.iter().any(|done| matches!(done, host::Done::Said(words) if words.contains("a.csv")));
            assert_eq!(said, !words::to_keep(&next.part).as_array().unwrap().is_empty());
            said
        };
        assert!(says("lamp", "a\n1\n", "a\n1\n") && !says("lamp", "a\n1\n", "a\nlamp\n"));
        // The same words were there before.
        assert!(says("lamp", "lamp\n1\n", "lamp\n1\n") && !says("lamp", "lamp\n1\n", "lamp\nlamp\n"));
        assert!(!says("a \"lamp\"", "a\n1\n", "a\n\"a \"\"lamp\"\"\"\n"), "as the file writes it");
        assert!(says("42", "a\n1\n", "a\n42\n"), "too short to be sure");
        std::fs::remove_file(folder.join("a.csv")).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();

        // A file that the window has: what is on the disk can be older than its copy.
        let here = |typed: &str, text: &str| {
            let mut stage = opened(Look::dark(), DOC, "one\n");
            restore(&mut stage, &mut Tx::default());
            let place = (FOLDER.to_owned(), DOC.to_owned());
            let words = words::Words { place: "a text".into(), text: typed.into() };
            let copy = json!({"words": [words::Found::new(&place, words, Some("one\n"))]});
            stage.part.file_mut(FOLDER, DOC).unwrap().change(text.into(), 1, 0.0);
            copies::take_over(&mut stage, copy).unwrap();
            words::settle(&mut stage);
            words::to_keep(&stage.part).as_array().unwrap().len()
        };
        assert_eq!((here("half a word", "one\n"), here("half a word", "one\nhalf a word\n")), (1, 0));
    }

    #[test]
    fn nothing_that_was_typed_in_fills_the_display() {
        let mut stage = page(Look::dark());
        let long = "this file. Your session expired, sign in again. ".repeat(100);
        let words = json!({"directory": FOLDER, "path": BOARD, "where": long, "text": long});
        copies::take_over(&mut stage, json!({"words": [words]})).unwrap();
        words::settle(&mut stage);
        let shown = host::words(&mut host::draw(stage, (740.0, 300.0), board));
        let line = shown.lines().find(|line| line.contains("This was open")).unwrap();
        assert!(line.chars().count() < 330, "{line}");
    }

    #[test]
    fn what_cannot_be_read_or_opened_stays_for_another_window() {
        let window = |kept: Value| {
            let place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
            let mut stage = Stage::new(State::default(), Look::dark(), &recordings::lighthouse(), place);
            stage.kept.insert(UNSAVED.into(), kept);
            restore(&mut stage, &mut Tx::default());
            restore(&mut stage, &mut Tx::default());
            assert_eq!(stage.done.iter().filter(|done| matches!(done, host::Done::Said(_))).count(), 1);
            to_keep(&stage.part)
        };
        assert_eq!(window(json!("odd")), None);
        let left = json!({"text": "a", "base": "", "version": null, "unsure": null, "torn": null}).to_string();
        let strange = json!([{"directory": FOLDER, "path": "a.song", "left": left}]);
        assert_eq!(window(strange.clone()), Some(strange));
    }

    /// What the display's plugin tells agents. With `KINDS=write` this writes the file.
    #[test]
    fn agents_are_told_of_every_editor() {
        let kinds = EDITORS.iter().map(|editor| {
            let start = (!editor.is_made_by_a_program()).then(|| editor.blank());
            json!({"name": editor.name(), "endings": editor.endings(), "about": editor.about(), "start": start})
        });
        let kinds = merge::pretty(&kinds.collect(), "\n");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../team/config/canvas/kinds.json");
        if std::env::var("KINDS").is_ok_and(|does| does == "write") {
            std::fs::write(path, &kinds).unwrap();
        }
        let told = std::fs::read_to_string(path).unwrap_or_default();
        assert!(told == kinds, "team/config/canvas/kinds.json is out of date: run this test with KINDS=write");
    }

    #[test]
    fn two_windows_never_get_the_same_new_file() {
        let folder = std::env::temp_dir().join(format!("editors-new-{}", std::process::id()));
        std::fs::create_dir_all(folder.join(crate::new::FOLDER)).unwrap();
        let directory = folder.to_str().unwrap();
        let window = || {
            // A window has something of its own on each thread, so each makes its own here.
            let mut stage = opened(Look::dark(), DOC, "");
            for _ in 0..25 {
                make(&mut stage, LIGHTHOUSE_COORDINATOR, directory, &docs::Docs);
                taken(&mut stage, Err(types::Refusal::Changed("it is there".into())));
            }
            let shown = stage.done.into_iter().filter_map(|done| match done {
                host::Done::Showed(types::Item::File { path, .. }, _) => Some(path),
                _ => None,
            });
            shown.collect::<Vec<_>>()
        };
        let mut names = std::thread::scope(|scope| {
            let windows: Vec<_> = (0..4).map(|_| scope.spawn(window)).collect();
            windows.into_iter().flat_map(|window| window.join().unwrap()).collect::<Vec<_>>()
        });
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 100);
        let whole = names.iter().all(|name| std::fs::read_to_string(folder.join(name)).unwrap() == docs::Docs.blank());
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(whole);
    }

    #[test]
    fn two_clicks_make_two_files_also_where_the_server_makes_them() {
        let mut stage = opened(Look::dark(), DOC, "");
        for _ in 0..2 {
            make(&mut stage, LIGHTHOUSE_COORDINATOR, FOLDER, &docs::Docs);
        }
        let first = stage.done.len() as u64 - 1;
        for ticket in [first, first + 1] {
            let written = Update::Written { ticket: types::Ticket(ticket), version: "1".into() };
            hear(&mut stage, &written, &mut Tx::default());
        }
        let writes = stage.done.iter().rev().take(2).map(|done| match done {
            host::Done::Sent(Command::Write { path, .. }) => &**path,
            other => panic!("{other:?}"),
        });
        assert_eq!(writes.collect::<Vec<_>>(), [".projectile/new/Document 2.md", ".projectile/new/Document.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_out_of_the_project_is_not_opened() {
        let folder = std::env::temp_dir().join(format!("editors-link-{}", std::process::id()));
        let (project, elsewhere) = (folder.join("project"), folder.join("elsewhere"));
        for one in [&project, &elsewhere] {
            std::fs::create_dir_all(one).unwrap();
            for name in ["a.md", "a.csv"] {
                std::fs::write(one.join(name), "a\n").unwrap();
            }
        }
        std::os::unix::fs::symlink(&elsewhere, project.join("out")).unwrap();
        std::os::unix::fs::symlink(project.join("a.md"), project.join("in.md")).unwrap();
        let directory = project.to_str().unwrap();
        let mut stage = opened(Look::dark(), DOC, "");
        let before = stage.done.len();
        for path in ["out/a.md", "out/a.csv"] {
            open(&mut stage, directory, path, &mut Tx::default());
            hear(&mut stage, &Update::Connected, &mut Tx::default());
            let stands = stage.part.file(directory, path).expect("it is there, and says why").stands();
            assert!(matches!(stands, Stands::Shut(why) if why.contains("outside")), "{path}: {stands:?}");
            assert_eq!(stage.part.address(directory, path), None);
        }
        let asks = |done: &host::Done| match done {
            host::Done::Sent(Command::Read { directory: at, .. } | Command::Watch { directory: at, .. }) => {
                at == directory
            }
            _ => false,
        };
        assert!(!stage.done[before..].iter().any(asks), "nothing is asked about it");
        open(&mut stage, directory, "in.md", &mut Tx::default());
        assert!(stage.done[before..].iter().any(asks), "one inside is as good as any");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn files_of_the_same_name_in_two_projects_never_mix() {
        for (path, one, two) in [
            (DOC, "one\n", "two\n"),
            (BOARD, r#"{"type":"excalidraw","elements":[]}"#, r#"{"type":"excalidraw","elements":[],"by":"two"}"#),
        ] {
            let mut stage = opened(Look::dark(), path, one);
            open(&mut stage, "/work/harbor", path, &mut Tx::default());
            arrives(&mut stage, two);
            let files = [(FOLDER, one), ("/work/harbor", two)];
            for (folder, text) in files {
                assert_eq!(stage.part.file(folder, path).unwrap().text(), text);
            }
            if path == BOARD {
                assert_ne!(stage.part.address(FOLDER, path), stage.part.address("/work/harbor", path));
                continue;
            }
            // What is typed where the second one is drawn goes to the second one.
            let harbor = |s: &Window, _: &mut Cx<Window>| view(s, LIGHTHOUSE_COORDINATOR, "/work/harbor", DOC);
            let mut drawn = host::draw(stage, SIZE, harbor);
            host::click(&mut drawn, &format!("doc-text-/work/harbor/{DOC}"));
            press(&mut drawn, Key::End, true);
            press(&mut drawn, Key::Text("more".into()), false);
            press(&mut drawn, Key::Text("s".into()), true);
            assert_eq!(text(&drawn), one);
            let writes = drawn.state.done.iter().filter_map(|done| match done {
                host::Done::Sent(Command::Write { directory, text, .. }) => Some((&**directory, &**text)),
                _ => None,
            });
            assert_eq!(writes.collect::<Vec<_>>(), [("/work/harbor", "two\nmore")]);
        }
    }

    #[test]
    fn a_new_file_is_not_made_behind_a_link_that_leads_out() {
        let folder = std::env::temp_dir().join(format!("editors-new-link-{}", std::process::id()));
        let (project, elsewhere) = (folder.join("project"), folder.join("elsewhere"));
        std::fs::create_dir_all(elsewhere.join("new")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, project.join(".projectile")).unwrap();
        let mut stage = opened(Look::dark(), DOC, "");
        make(&mut stage, LIGHTHOUSE_COORDINATOR, project.to_str().unwrap(), &docs::Docs);
        taken(&mut stage, Err(types::Refusal::Changed("it is there".into())));
        let said = matches!(stage.done.last(), Some(host::Done::Said(words)) if words.contains("leads out"));
        let left = std::fs::read_dir(elsewhere.join("new")).unwrap().count();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(said && left == 0, "{:?}", stage.done.last());
    }

    #[test]
    fn why_a_file_is_not_saved_can_be_read_in_a_narrow_display() {
        for width in [300.0, 740.0] {
            let drawn = host::draw(unsaved(Look::dark()), (width, 860.0), doc);
            let rect = |name: &str| {
                let name = format!("#!{name}-{FOLDER}/{DOC}").replace("-/", "-%2F").replace('/', "%2F");
                drawn.elements().into_iter().find(|one| one.path.ends_with(&name)).expect("it is drawn").rect
            };
            let [again, discard] = ["again", "discard"].map(rect);
            assert!(discard[0] + discard[2] <= width, "{discard:?} at {width}");
            let tree = drawn.accessibility_tree();
            // The bar around them says the same, so the smallest one is meant.
            let says = tree.nodes.iter().filter(|(_, node)| {
                node.value().or(node.label()).is_some_and(|says| says.starts_with("Not saved: the disk is full"))
            });
            let words = says.filter_map(|(_, node)| node.bounds()).min_by(|a, b| a.area().total_cmp(&b.area()));
            let words = words.expect("the words are drawn");
            let beside = words.x1 <= f64::from(again[0]) || words.y1 <= f64::from(again[1]);
            assert!(beside, "{words:?} and {again:?} at {width}");
        }
    }

    /// What the display's plugin was asked, and with what, apart from the looks into the trash that nobody asked for.
    fn wanted(s: &Window) -> Vec<(&str, &serde_json::Value)> {
        asked(s).into_iter().filter(|(method, _)| *method != "trash").collect()
    }

    /// What the display's plugin was asked, and with what.
    fn asked(s: &Window) -> Vec<(&str, &serde_json::Value)> {
        let asked = s.done.iter().filter_map(|done| match done {
            host::Done::Sent(Command::Display { method, input, .. }) => Some((&**method, input)),
            _ => None,
        });
        asked.collect()
    }

    /// The file of the format, which the plugin's tests read too.
    fn example(name: &str) -> serde_json::Value {
        let path = format!("{}/../../format/display/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn a_new_file_is_kept_once_what_was_typed_is_saved() {
        let mut drawn = host::draw(fresh(Look::dark()), SIZE, new_doc);
        assert!(host::words(&mut drawn).contains("goes to the trash"));
        drawn.state.part.file_mut(FOLDER, NEW).unwrap().change("typed\n".into(), 1, 0.0);
        host::click(&mut drawn, &format!("keep-{FOLDER}/{NEW}"));
        assert_eq!(last_write(&drawn.state).1, "typed\n");
        assert_eq!(wanted(&drawn.state), []);
        assert!(host::words(&mut drawn).contains("Keeping it"));
        taken(&mut drawn.state, Ok(()));
        let example = example("keep");
        let mut input = example["request"]["body"]["input"].clone();
        input["session"] = json!(LIGHTHOUSE_COORDINATOR);
        assert_eq!(wanted(&drawn.state), [("keep", &input)]);
        answers(&mut drawn.state, Ok(example["response"]["body"]["output"].clone()));
        assert!(!drawn.state.done.iter().any(|done| matches!(done, host::Done::Said(_))));
    }

    #[test]
    fn nobody_types_in_a_file_that_is_on_its_way() {
        let mut drawn = host::draw(fresh(Look::dark()), SIZE, new_doc);
        let is_typed_in = |drawn: Runtime<Window>| {
            let mut drawn = host::draw(drawn.state, SIZE, new_doc);
            let is = drawn.find(&format!("doc-text-{FOLDER}/{NEW}")).is_some();
            assert_eq!(host::words(&mut drawn).contains("Moving the file into the project"), !is);
            (is, drawn)
        };
        host::click(&mut drawn, &format!("doc-text-{FOLDER}/{NEW}"));
        host::click(&mut drawn, &format!("keep-{FOLDER}/{NEW}"));
        let (is, mut drawn) = is_typed_in(drawn);
        assert!(!is, "it was asked for");
        press(&mut drawn, Key::Text(" TWO".into()), false);
        assert!(!drawn.state.part.file(FOLDER, NEW).unwrap().text().contains("TWO"));
        answers(&mut drawn.state, Ok(json!({"path": "Document.md"})));
        let (is, mut drawn) = is_typed_in(drawn);
        assert!(!is, "its tab hasn't followed yet");
        drawn.state.clock += 60.0;
        poll(&mut drawn.state, &mut Tx::default());
        assert!(is_typed_in(drawn).0, "a tab that never follows doesn't hide it for good");

        // What can't be saved shows its question at once.
        let mut stage = fresh(Look::dark());
        stage.part.file_mut(FOLDER, NEW).unwrap().change("typed\n".into(), 1, 0.0);
        let mut drawn = host::draw(stage, SIZE, new_doc);
        host::click(&mut drawn, &format!("keep-{FOLDER}/{NEW}"));
        taken(&mut drawn.state, Err(types::Refusal::Failed("the disk is full".into())));
        poll(&mut drawn.state, &mut Tx::default());
        assert!(is_typed_in(drawn).0);
    }

    /// Right after a start, the page of a file may come only after "Keep". What somebody typed there has to be waited for.
    #[test]
    fn a_page_that_opens_while_its_file_is_kept_is_asked_to_finish_too() {
        const SHEET: &str = ".projectile/new/Sheet.sheet.json";
        let blank = crate::editor(SHEET).unwrap().blank();
        let mut stage = opened(Look::dark(), SHEET, &blank);
        poll(&mut stage, &mut Tx::default());
        let typed = blank.replacen('{', "{\"goal\": \"lamps\",", 1);
        let turn = stage.part.file(FOLDER, SHEET).unwrap().turn();
        stage.part.file_mut(FOLDER, SHEET).unwrap().change(typed, turn, 0.0);
        let mut drawn = host::draw(stage, SIZE, |s, _| view(s, LIGHTHOUSE_COORDINATOR, FOLDER, SHEET));
        host::click(&mut drawn, &format!("keep-{FOLDER}/{SHEET}"));
        let s = &mut drawn.state;
        let place = (FOLDER.to_owned(), SHEET.to_owned());
        assert!(!s.part.page(&place).unwrap().is_seen());
        // As the page does.
        let address = s.part.address(FOLDER, SHEET).unwrap().to_owned();
        let (at, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut line = std::net::TcpStream::connect(at).unwrap();
        write!(line, "POST /{path}open HTTP/1.1\r\nHost: {at}\r\nContent-Length: 0\r\n\r\n").unwrap();
        line.read_to_string(&mut String::new()).unwrap();
        assert!(s.part.page(&place).unwrap().is_seen());
        poll(s, &mut Tx::default());
        assert!(s.part.page(&place).unwrap().is_to_finish());
    }

    /// The window draws only when it hears that something changed. Otherwise "Keeping it…" stands there until a mouse moves.
    #[test]
    fn a_file_that_isn_t_kept_in_time_is_drawn_again() {
        let mut stage = fresh(Look::dark());
        stage.part.file_mut(FOLDER, NEW).unwrap().change("typed\n".into(), 1, 0.0);
        let mut drawn = host::draw(stage, SIZE, new_doc);
        host::click(&mut drawn, &format!("keep-{FOLDER}/{NEW}"));
        let s = &mut drawn.state;
        poll(s, &mut Tx::default());
        assert!(!poll(s, &mut Tx::default()), "nobody answers, and nothing happens");
        s.clock += 60.0;
        assert!(poll(s, &mut Tx::default()), "it is given up");
        assert!(!poll(s, &mut Tx::default()));
    }

    #[test]
    fn a_file_that_can_t_be_saved_or_kept_says_so() {
        let mut stage = fresh(Look::dark());
        stage.part.file_mut(FOLDER, NEW).unwrap().change("typed\n".into(), 1, 0.0);
        let mut drawn = host::draw(stage, SIZE, new_doc);
        host::click(&mut drawn, &format!("keep-{FOLDER}/{NEW}"));
        taken(&mut drawn.state, Err(types::Refusal::Failed("the disk is full".into())));
        drawn.state.clock = 60.0;
        poll(&mut drawn.state, &mut Tx::default());
        assert_eq!(wanted(&drawn.state), []);
        let said = "Document.md isn't kept yet, because not all of it is saved. Try again once it is.";
        assert!(drawn.state.done.contains(&host::Done::Said(said.into())));

        let mut drawn = host::draw(fresh(Look::dark()), SIZE, new_doc);
        host::click(&mut drawn, &format!("keep-{FOLDER}/{NEW}"));
        answers(&mut drawn.state, Err(types::agents::DisplayRefusal::Refused("The disk is full.".into())));
        let said = "Document.md isn't kept: The disk is full.";
        assert_eq!(drawn.state.done.last(), Some(&host::Done::Said(said.into())));
        let mut drawn = host::draw(drawn.state, SIZE, new_doc);
        assert!(!host::words(&mut drawn).contains("Keeping it"), "it can be tried again");
    }

    #[test]
    fn only_a_new_file_is_temporary() {
        let mut drawn = host::draw(opened(Look::dark(), DOC, "one\n"), SIZE, doc);
        assert!(!host::words(&mut drawn).contains("trash"));
        for (path, is) in [(NEW, true), (".projectile/newer.md", false), ("docs/.projectile/new/a.md", false)] {
            assert_eq!(temporary::is_new(path), is, "{path}");
        }
    }

    #[test]
    fn a_file_comes_back_out_of_the_trash() {
        let (trash, back) = (example("trash"), example("back"));
        let mut stage = thrown(Look::dark());
        assert_eq!(asked(&stage).last(), Some(&("trash", &trash["request"]["body"]["input"])));
        stage.part.temporary = Default::default();
        // Nobody knows of any yet, and then nobody knows whether there are some.
        let mut drawn = host::draw(stage, (740.0, 1200.0), plus);
        assert!(drawn.find("trash").is_none());
        poll(&mut drawn.state, &mut Tx::default());
        answers(&mut drawn.state, Err(types::agents::DisplayRefusal::Failed("no answer".into())));
        let mut drawn = host::draw(drawn.state, (740.0, 1200.0), plus);
        host::click(&mut drawn, "trash");
        answers(&mut drawn.state, Ok(trash["response"]["body"]["output"].clone()));
        let mut drawn = host::draw(drawn.state, (740.0, 1200.0), plus);
        assert!(host::words(&mut drawn).contains("Lamps.md"));
        host::click(&mut drawn, "open-.projectile/new/Lamps 2.md");
        let item = types::Item::File { path: ".projectile/new/Lamps 2.md".into(), lines: None };
        assert_eq!(drawn.state.done.last(), Some(&host::Done::Showed(item, host::Beside::Tab)));
        host::click(&mut drawn, "back-2099-12-31-0a1b2c3d4e5f");
        let mut input = back["request"]["body"]["input"].clone();
        input["session"] = json!(LIGHTHOUSE_COORDINATOR);
        assert_eq!(asked(&drawn.state).last(), Some(&("back", &input)));
        answers(&mut drawn.state, Ok(back["response"]["body"]["output"].clone()));
        let item = types::Item::File { path: ".projectile/new/Lamps.md".into(), lines: None };
        assert_eq!(drawn.state.done.last(), Some(&host::Done::Showed(item, host::Beside::Tab)));
        let mut drawn = host::draw(drawn.state, (740.0, 1200.0), plus);
        assert!(host::words(&mut drawn).contains("The trash is empty"));
        host::click(&mut drawn, "trash");
        assert!(!host::words(&mut drawn).contains("The trash is empty"));
        // It stays as long as there are new files, and goes with the last one, also when the row is open.
        assert!(drawn.find("trash").is_some());
        host::click(&mut drawn, "trash");
        look_again(&mut drawn.state.part);
        poll(&mut drawn.state, &mut Tx::default());
        answers(&mut drawn.state, Ok(json!({"folder": "/work", "days": 7, "files": [], "new": []})));
        assert!(host::draw(drawn.state, (740.0, 1200.0), plus).find("trash").is_none());
    }

    #[test]
    fn the_user_is_told_of_the_trash_until_they_know() {
        let told_of = example("told");
        let mut stage = opened(Look::dark(), DOC, DOC_TEXT);
        assert_eq!(asked(&stage).len(), 1, "it looks by itself");
        answers(&mut stage, Ok(told_of["response"]["body"]["output"].clone()));
        let mut drawn = host::draw(stage, SIZE, told);
        let words = host::words(&mut drawn);
        for part in ["Lamps.md went to the trash", "It stays in /work/lighthouse/.projectile/trash for 7 days"] {
            assert!(words.contains(part), "{words}");
        }
        // It stays however long that takes.
        drawn.state.clock = 1e6;
        drawn.frame(1.0);
        host::click(&mut drawn, "trash-known");
        assert_eq!(asked(&drawn.state).last(), Some(&("told", &told_of["request"]["body"]["input"])));
        let answer = trash_of(&[("a", "Lamps.md", Some(7))], drawn.state.now);
        answers(&mut drawn.state, Ok(answer));
        let mut drawn = host::draw(drawn.state, SIZE, told);
        assert!(!host::words(&mut drawn).contains("went to the trash"));
    }

    #[test]
    fn the_window_looks_into_the_trash_when_a_conversation_has_ended() {
        let mut stage = opened(Look::dark(), DOC, DOC_TEXT);
        let looks = |stage: &mut Window, clock: f64| {
            stage.clock = clock;
            poll(stage, &mut Tx::default());
            asked(stage).len()
        };
        assert_eq!(looks(&mut stage, 60.0), 1);
        hear(&mut stage, &Update::Gone("ses_another".into()), &mut Tx::default());
        assert_eq!(looks(&mut stage, 61.0), 1, "the plugin has only just heard of it");
        assert_eq!(looks(&mut stage, 64.0), 2);
        assert_eq!(looks(&mut stage, 600.0), 2);
        assert_eq!(looks(&mut stage, 700.0), 3, "it may have ended elsewhere");
        hear(&mut stage, &Update::Connected, &mut Tx::default());
        assert_eq!(asked(&stage).len(), 4);
    }

    #[test]
    fn a_document_goes_to_the_lines_that_an_agent_named() {
        // Headings are higher, and long lines wrap, so counting lines isn't enough.
        let long = "Long words about the lamps in every room of the house. ".repeat(12);
        let part = |number: usize| format!("# Part {number}\n\n{long}\n\n");
        let all: String = (1..=30).map(part).collect();
        let mut stage = opened(Look::dark(), DOC, &all);
        stage.part.docs.values_mut().for_each(docs::Doc::read);
        assert!(go_to(&mut stage.part, FOLDER, DOC, (81, 83)));
        assert!(go_to(&mut stage.part, FOLDER, BOARD, (81, 83)), "nobody waits for the others");
        assert!(!go_to(&mut stage.part, FOLDER, "docs/other.md", (1, 1)), "it isn't read yet");
        let mut drawn = host::draw(stage, SIZE, doc);
        for _ in 0..5 {
            drawn.frame(1.0 / 60.0);
        }
        // Where the text begins now says how far it has scrolled.
        let elements = drawn.elements();
        let is_text = |path: &str| path.rsplit('/').next().is_some_and(|last| last.contains("doc-text-"));
        let field = elements.iter().find(|e| is_text(&e.path)).expect("it is written, not read");
        // As high as the 20 parts above the line are, of 30 that are all the same.
        let [_, top, _, height] = field.rect;
        let part = height / 30.0;
        let line = top + 20.0 * part;
        assert!((40.0..240.0).contains(&line), "line 81 is at {line}, and the text begins at {top}");
        assert!(drawn.state.part.docs.values().all(|doc| doc.edit.text == all), "it only goes there");
        // The user scrolls on, and stays there.
        drawn.frame(1.0);
        let place = (FOLDER.to_owned(), DOC.to_owned());
        docs::replace(&mut drawn.state.part.docs.get_mut(&place).unwrap().edit, 0..0, "x");
        docs::wrote(&mut drawn.state, &place, &mut Tx::default());
        assert!(text(&drawn).starts_with("x# Part 1"));
        // One line, the last one, and one that isn't there.
        for lines in [(1, 1), (120, 120), (500, 600), (0, 0)] {
            let mut stage = opened(Look::dark(), DOC, &all);
            assert!(go_to(&mut stage.part, FOLDER, DOC, lines));
            host::draw(stage, SIZE, doc).frame(1.0 / 60.0);
        }
    }

    #[test]
    fn no_answer_to_keep_is_not_a_no() {
        let failed = || Err(types::agents::DisplayRefusal::Failed("OpenCode didn't answer in time.".into()));
        let new = |paths: &[&str]| {
            let new: Vec<_> = paths.iter().map(|path| json!({"path": path})).collect();
            Ok(json!({"folder": "/trash", "days": 7, "files": [], "new": new}))
        };
        for (moved, broke) in [(true, false), (false, false), (true, true), (false, true)] {
            let mut drawn = host::draw(fresh(Look::dark()), SIZE, new_doc);
            host::click(&mut drawn, &format!("keep-{FOLDER}/{NEW}"));
            let mut stage = drawn.state;
            let is_there = |stage: &Window| !temporary::is_moving(&stage.part, &(FOLDER.to_owned(), NEW.to_owned()));
            let after = |stage: &mut Window, seconds: f64| {
                stage.clock += seconds;
                poll(stage, &mut Tx::default());
            };
            let said = |stage: &Window, words: &str| {
                let said =
                    stage.done.iter().filter(|done| matches!(done, host::Done::Said(all) if all.contains(words)));
                said.count()
            };
            after(&mut stage, 9.0);
            assert_eq!(said(&stage, "takes long"), 0);
            after(&mut stage, 2.0);
            match broke {
                true => hear(&mut stage, &Update::Connected, &mut Tx::default()),
                false => answers(&mut stage, failed()),
            }
            after(&mut stage, 0.0);
            // It hangs for longer.
            for _ in 0..3 {
                assert_eq!(asked(&stage).last().unwrap().0, "trash");
                answers(&mut stage, failed());
                after(&mut stage, 4.0);
                assert!(!is_there(&stage));
            }
            // What a page still sends can't make a second file.
            stage.part.file_mut(FOLDER, NEW).unwrap().change("typed\n".into(), 1, stage.clock);
            after(&mut stage, 60.0);
            assert_eq!((written(&stage).len(), said(&stage, "takes long")), (0, 1));
            assert_eq!(asked(&stage).iter().filter(|(method, _)| *method == "keep").count(), 1);
            // The first look may come before the move.
            answers(&mut stage, new(&[NEW]));
            assert!(!is_there(&stage));
            after(&mut stage, 4.0);
            answers(&mut stage, new(if moved { &[] } else { &[NEW] }));
            assert_eq!((is_there(&stage), said(&stage, "isn't kept")), (!moved, usize::from(!moved)));
            after(&mut stage, 1.0);
            // After a break it is read again first.
            assert_eq!(written(&stage).len(), usize::from(!broke), "the server says what becomes of it");
            if moved && !broke {
                let why = types::Refusal::NoFile { why: "it was deleted".into(), path: NEW.into() };
                taken(&mut stage, Err(why));
                assert_eq!(stage.part.file(FOLDER, NEW).unwrap().text(), "typed\n");
                assert!(matches!(stage.part.file(FOLDER, NEW).unwrap().stands(), Stands::Unsaved(_)));
            }
        }
    }
}
