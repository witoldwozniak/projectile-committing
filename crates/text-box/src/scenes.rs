use super::*;
use host::{Place, Stage};
use look::Look;
use rune::{Cx, TextEdit, col, spacer};
use types::recordings::{self, LIGHTHOUSE_COORDINATOR as SESSION};

type Window = Stage<State>;

impl TextBoxHost for Window {
    fn text_box(&self) -> &State {
        &self.part
    }
    fn text_box_mut(&mut self) -> &mut State {
        &mut self.part
    }
}

pub fn scenes() -> Vec<Scene> {
    vec![
        Scene::new("text-box/empty", "The text box before anything is written", (760.0, 80.0), empty, draw),
        Scene::new("text-box/written", "The text box with a draft in it", (760.0, 80.0), written, draw),
    ]
}

fn empty(look: Look) -> Window {
    let mut state = State::default();
    state.insert(Draft::new(SESSION.into(), "/work/lighthouse".into()));
    Stage::new(state, look, &recordings::lighthouse(), Place::Session(SESSION.into()))
}

fn written(look: Look) -> Window {
    let mut stage = empty(look);
    stage.part.draft_mut(SESSION).expect("just made").edit = TextEdit::new("Is the lamp lit at dusk?");
    stage
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    col().w_full().h_full().fill(s.look.chat).child(spacer()).child(view(s, SESSION))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_another_part_inserts_goes_behind_what_was_written() {
        let mut stage = written(Look::dark());
        let comment = Insert::Comment { path: "guide.md".into(), lines: (3, 4), text: "Which one?".into() };
        insert(&mut stage, SESSION, comment, &mut Tx::default());
        let wanted = "Is the lamp lit at dusk?\nguide.md:3-4: Which one?";
        assert_eq!(stage.part.draft(SESSION).unwrap().edit.text, wanted);
    }

    #[test]
    fn a_message_that_was_not_sent_is_drawn_again() {
        let mut stage = written(Look::dark());
        let text = stage.part.draft_mut(SESSION).unwrap().post("msg_1".into()).unwrap();
        let why = types::Refusal::Failed("no connection".into());
        let back = Update::NotSent { session: SESSION.into(), message: "msg_1".into(), text, files: Vec::new(), why };
        hear(&mut stage, &back, &mut Tx::default());
        let mut drawn = host::draw(stage, (760.0, 80.0), draw);
        assert!(host::words(&mut drawn).contains("Is the lamp lit at dusk?"));
    }
}
