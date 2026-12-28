//! The "Approvals and questions" part, connected to the window.

use approvals::{ApprovalsHost, State};
use opencode_kit::model::{AutomationTrigger, Pending};
use opencode_ui::palette::Pal;
use opencode_ui::popup;
use rune::{El, KeyEvent, Tx};
use session_view::dock::{self, Dock, DockHost};
use types::{Answer, Ask, Questions, Request, Update, tracker};

use crate::app::{App, Page};

#[derive(Default)]
pub struct Part {
    pub state: State,
    /// Nothing is drawn from it. See [`DockHost`] below.
    dock: Dock,
}

impl ApprovalsHost for App {
    fn approvals(&self) -> &State {
        &self.approvals.state
    }
    fn approvals_mut(&mut self) -> &mut State {
        &mut self.approvals.state
    }
}

/// What stands in the text box's place in the open session.
fn face(s: &App) -> Option<String> {
    (s.page == Page::Talk).then(|| approvals::face(s, s.here(), &s.writing().directory)).flatten()
}

/// Swaps the text box for what waits, and back.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let focused = s.focused;
    s.approvals.state.focus(focused);
    let changed = ::approvals::poll(s, tx) | dock::permission::sync(s);
    let face = face(s);
    let waits = face.is_some();
    if s.page == Page::Start || !s.approvals.state.shows(face) {
        return changed;
    }
    popup::dismiss(s, tx);
    if waits {
        focus(s, tx);
    } else {
        // The text box takes the keyboard back, and a thread has none.
        let writes = s.writes();
        s.writing_mut().edit.focused = writes;
    }
    true
}

/// The window shows something else now.
pub fn moved(s: &mut App) {
    let face = face(s);
    s.approvals.state.moved(face);
}

/// Gives the keyboard to what waits here, if something does. It goes to the card and not to a button, so that a key that
/// was meant for the text box presses nothing.
pub fn focus(s: &mut App, tx: &mut Tx) -> bool {
    let card = approvals::card(s, s.here(), &s.writing().directory);
    if let Some(card) = &card {
        s.writing_mut().edit.focused = false;
        tx.focus(card.clone(), false);
    }
    card.is_some()
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::approvals::hear_tracker(s, update, tx);
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    ::approvals::hear(s, update, tx);
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ::approvals::key(s, ev, tx)
}

/// The request to answer first in `session`.
pub fn first<'a>(s: &'a App, session: &str) -> Option<&'a Request> {
    approvals::waiting(s, session, s.directory_of(session).unwrap_or_default()).first().copied()
}

/// What waits in the open session, in the place of its text box.
pub fn request(s: &App, _: &Pal) -> Option<El> {
    approvals::view(s, s.here(), &s.writing().directory)
}

/// What to say when a question waits whose every field is of a kind OpenCode's client leaves out, such as a link to open.
pub fn trouble(s: &App) -> Option<String> {
    let empty = |request: &&Request| matches!(&request.ask, Ask::Questions(Questions { questions, .. }) if questions.is_empty());
    let waits = approvals::waiting(s, s.here(), &s.writing().directory);
    let words = "An agent asks for something this app can't show, and waits. Answer it in OpenCode's own app.";
    waits.iter().any(empty).then(|| words.to_owned())
}

/// OpenCode's text box asks whether something waits in its place, and doesn't take keys then. This goes with it. What waits
/// is drawn and answered by our own view.
impl DockHost for App {
    fn dock(&self) -> &Dock {
        &self.approvals.dock
    }
    fn dock_mut(&mut self) -> &mut Dock {
        &mut self.approvals.dock
    }
    fn dock_pending(&self, id: &str) -> Vec<Pending> {
        let ours = approvals::waiting(self, id, self.directory_of(id).unwrap_or_default());
        let shown = |pending: &&Pending| ours.iter().any(|request| request.id == pending.id());
        self.agents.raw_requests().filter(shown).cloned().collect()
    }
    fn dock_parent(&self, id: &str) -> Option<String> {
        self.store.family.parent(id).map(str::to_owned)
    }
    fn dock_permission_menu(&self, _: &str, _: El) -> El {
        unreachable!("OpenCode's approvals aren't drawn")
    }
    fn dock_automation_schedule(&self, _: &AutomationTrigger) -> String {
        unreachable!("OpenCode's approvals aren't drawn")
    }
    /// Only the window's tests call it.
    fn dock_reply_permission(&mut self, id: &str, decision: &str) {
        let answer = match decision {
            "once" => Answer::Once,
            "always" => Answer::Always,
            "reject" => Answer::Reject,
            other => unreachable!("OpenCode knows no decision {other}"),
        };
        let here = self.here().to_owned();
        approvals::give(self, &here, id, answer, &Tx::default());
    }
    fn dock_submit_form(&mut self, _: &str) {
        unreachable!("OpenCode's questions aren't drawn")
    }
    fn dock_dismiss_form(&mut self, _: &str) {
        unreachable!("OpenCode's questions aren't drawn")
    }
    fn dock_waiting(&self, id: &str) -> bool {
        self.store.request(id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use opencode::testing::{approval, session};
    use rune::{AppSpec, Env, Key, Runtime};

    use super::*;
    use crate::kept::Kept;
    use crate::launch::{Conversation, Launch};

    const ROOT: &str = "ses_root";
    const CARD: &str = "request-per_ses_root";

    /// The window, drawn as [`crate::view::view`] has it, on a conversation that exists.
    fn window() -> Runtime<App> {
        let (agents, _) = opencode::testing::opencode();
        let conversation = Conversation::Open(ROOT.into());
        let kept = Kept::read(crate::kept::tests::nowhere()).unwrap();
        let mut app = App::new(Launch { agents, directory: "/work".into(), conversation, start: false, kept });
        app.agents.hear_info(session(ROOT, None, "/work", 1));
        let size = (1000.0, 700.0);
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            ..AppSpec::new("test", size, || unreachable!("the state is made here"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(true, 1.0));
        drawn.window_focus(true);
        frame(&mut drawn);
        drawn
    }

    fn frame(drawn: &mut Runtime<App>) {
        for _ in 0..3 {
            let now = drawn.state.clock + 0.1;
            drawn.update(|s, tx| {
                s.poll(now, tx);
            });
            drawn.frame(0.1);
        }
    }

    fn event(drawn: &mut Runtime<App>, ty: &str, mut data: serde_json::Value) {
        data["sessionID"] = ROOT.into();
        drawn.state.agents.hear_event(ty, &data);
        frame(drawn);
    }

    fn press(drawn: &mut Runtime<App>, key: Key) {
        let key = KeyEvent { key, mods: rune::Mods::default() };
        drawn.key(key.clone());
        drawn.key_up(key);
        frame(drawn);
    }

    #[test]
    fn an_approval_stands_in_the_text_boxs_place_and_gets_the_keyboard() {
        let mut drawn = window();
        assert!(drawn.find("prompt").is_some() && drawn.find(CARD).is_none());
        press(&mut drawn, Key::Text("Hel".into()));
        event(&mut drawn, "permission.asked", approval(ROOT));
        assert!(drawn.find("prompt").is_none() && drawn.find(CARD).is_some());
        drawn.state.approvals.state.grow_old();
        // What was meant for the text box goes nowhere, and presses no button.
        [Key::Text("l".into()), Key::Text(" ".into()), Key::Enter].into_iter().for_each(|key| press(&mut drawn, key));
        assert_eq!(drawn.state.writing().edit.text, "Hel");
        assert!(!drawn.state.store.answering("per_ses_root"));
        // From the card, Tab goes to its first button.
        press(&mut drawn, Key::Tab);
        press(&mut drawn, Key::Text(" ".into()));
        assert!(drawn.state.store.answering("per_ses_root"));
        event(&mut drawn, "permission.replied", serde_json::json!({"requestID": "per_ses_root"}));
        assert!(drawn.find("prompt").is_some() && drawn.find(CARD).is_none());
        press(&mut drawn, Key::Text("lo".into()));
        assert_eq!(drawn.state.writing().edit.text, "Hello");
    }

    #[test]
    fn a_click_counts_in_a_window_that_has_been_in_front_for_a_while() {
        let mut drawn = window();
        event(&mut drawn, "permission.asked", approval(ROOT));
        let click = |drawn: &mut Runtime<App>| {
            let (x, y) = drawn.find("once-per_ses_root").unwrap();
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            frame(drawn);
            drawn.state.store.answering("per_ses_root")
        };
        // The person comes back to the window, which the system tells the app.
        drawn.window_focus(false);
        drawn.state.focused = false;
        frame(&mut drawn);
        drawn.window_focus(true);
        drawn.state.focused = true;
        frame(&mut drawn);
        drawn.state.approvals.state.grow_old();
        assert!(click(&mut drawn), "it is the first click since then, but the card could be read before");
    }
}
