use super::*;
use host::{Place, Stage};
use look::Look;
use rune::{Cx, ScrollSpec};
use types::recordings;

type Window = Stage<State>;

impl ConversationHost for Window {
    fn conversation(&self) -> &State {
        &self.part
    }
    fn conversation_mut(&mut self) -> &mut State {
        &mut self.part
    }
}

pub fn scenes() -> Vec<Scene> {
    vec![Scene::new("conversation/messages", "A plain row for each message", (760.0, 900.0), recorded, draw)]
}

fn recorded(look: Look) -> Window {
    let place = Place::Session(recordings::LIGHTHOUSE_COORDINATOR.into());
    Stage::new(State::default(), look, &recordings::lighthouse(), place)
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let messages = view(s, recordings::LIGHTHOUSE_COORDINATOR);
    col().w_full().h_full().fill(s.look.chat).scroll(ScrollSpec::default()).child(messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_with_words_gets_a_row() {
        let state = recorded(Look::dark());
        let talk = state.store.talk(recordings::LIGHTHOUSE_COORDINATOR).unwrap();
        let said: Vec<String> = talk
            .messages
            .iter()
            .filter(|message| !matches!(message, Message::Notice(notice) if notice.text.is_empty()))
            .map(|message| format!("message-{}", message.id()))
            .collect();
        assert!(said.len() > 3);
        let drawn = host::draw(state, (760.0, 900.0), draw);
        assert!(said.iter().all(|key| drawn.find(key).is_some()));
    }
}
