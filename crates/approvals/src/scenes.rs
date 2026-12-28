use super::*;
use host::{Place, Stage};
use look::Look;
use rune::{Cx, spacer};
use types::recordings::{self, Told};

type Window = Stage<State>;

const FOLDER: &str = "/work/lighthouse";

impl ApprovalsHost for Window {
    fn approvals(&self) -> &State {
        &self.part
    }
    fn approvals_mut(&mut self) -> &mut State {
        &mut self.part
    }
}

pub fn scenes() -> Vec<Scene> {
    vec![
        Scene::new("approvals/approval", "A tool that asks before it runs", (760.0, 160.0), approval, draw),
        Scene::new("approvals/question", "An agent that asks a question", (760.0, 160.0), question, draw),
    ]
}

/// The recording up to the first request that `wanted` accepts.
fn until(look: Look, wanted: fn(&Ask) -> bool) -> Window {
    let all = recordings::lighthouse();
    let asked = |told: &Told| matches!(&told.update, Update::Asked(request) if wanted(&request.ask));
    let at = all.iter().position(asked).expect("the recording has one of each");
    let Update::Asked(request) = &all[at].update else { unreachable!("just found") };
    let session = request.session.clone().expect("asked in a conversation");
    let mut stage = Stage::new(State::default(), look, &all[..=at], Place::Session(session));
    // Everything before it was answered.
    let before: Vec<String> =
        stage.store.requests().iter().map(|r| r.id.clone()).filter(|id| *id != request.id).collect();
    before.into_iter().for_each(|id| stage.hear(Update::Answered(id)));
    stage
}

fn approval(look: Look) -> Window {
    until(look, |ask| matches!(ask, Ask::Approval(_)))
}

fn question(look: Look) -> Window {
    until(look, |ask| matches!(ask, Ask::Questions(_)))
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let Place::Session(session) = &s.place else { unreachable!("the scenes open one") };
    col().w_full().h_full().fill(s.look.chat).child(spacer()).children(view(s, session, FOLDER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use host::Done;

    #[test]
    fn a_click_right_after_an_approval_appeared_is_ignored() {
        let mut stage = approval(Look::dark());
        let request = stage.store.requests()[0].id.clone();
        assert!(stage.part.shows(Some(request.clone())));
        assert!(!stage.part.shows(Some(request.clone())), "it stood there already");
        let mut drawn = host::draw(stage, (760.0, 160.0), draw);
        host::click(&mut drawn, &format!("once-{request}"));
        assert_eq!(drawn.state.done, []);
        drawn.state.part.grow_old();
        host::click(&mut drawn, &format!("once-{request}"));
        assert_eq!(drawn.state.done, [Done::Sent(Command::Answer { request, answer: Answer::Once })]);
    }

    #[test]
    fn a_request_waits_where_it_was_asked() {
        let stage = question(Look::dark());
        let Place::Session(session) = stage.place.clone() else { panic!("no session") };
        assert_eq!(waiting(&stage, &session, FOLDER).len(), 1);
        assert_eq!(waiting(&stage, "ses_other", FOLDER).len(), 0);
    }
}
