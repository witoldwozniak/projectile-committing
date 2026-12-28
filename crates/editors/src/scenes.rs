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
    ]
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
}
