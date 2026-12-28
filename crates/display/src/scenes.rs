use super::*;
use host::{Place, Stage};
use look::Look;
use rune::Cx;
use types::agents::Since;
use types::recordings::{self, LIGHTHOUSE_COORDINATOR};

type Window = Stage<State>;

impl DisplayHost for Window {
    fn display(&self) -> &State {
        &self.part
    }
    fn display_mut(&mut self) -> &mut State {
        &mut self.part
    }
}

pub fn scenes() -> Vec<Scene> {
    vec![Scene::new("display/chat", "The place for a thread's chat, among other tabs", (740.0, 860.0), recorded, draw)]
}

fn recorded(look: Look) -> Window {
    let place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    Stage::new(State::default(), look, &recordings::lighthouse(), place)
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let thread = s.store.threads(LIGHTHOUSE_COORDINATOR)[0].id.clone();
    let items = [
        Item::File { path: "docs/guide.md".into(), lines: None },
        Item::Chat { session: thread },
        Item::Changes { since: Since::LastCommit },
    ];
    view(s, &items, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_threads_chat_has_its_place() {
        let state = recorded(Look::dark());
        let thread = state.store.threads(LIGHTHOUSE_COORDINATOR)[0].id.clone();
        let mut drawn = host::draw(state, (740.0, 860.0), draw);
        assert!(drawn.find(&format!("chat-{thread}")).is_some());
        assert!(host::words(&mut drawn).contains("will be here"));
    }

    #[test]
    fn a_canvas_with_an_unknown_shape_is_said() {
        let mut stage = recorded(Look::dark());
        let tv = serde_json::json!({"revision": 1, "root": {"kind": "tv"}});
        let odd = Update::Display { ticket: None, session: LIGHTHOUSE_COORDINATOR.into(), answer: Ok(tv) };
        hear(&mut stage, &odd, &mut Tx::default());
        assert!(matches!(&stage.done[..], [host::Done::Said(words)] if words.starts_with("The canvas didn't change")));
    }
}
