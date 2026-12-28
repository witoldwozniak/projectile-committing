//! The "Approvals and questions" part, connected to the window.

use approvals::{ApprovalsHost, OnScreen, Polled, State};
use opencode_ui::palette::Pal;
use opencode_ui::popup;
use rune::{El, KeyEvent, Tx};
use types::{Ask, Questions, Request, Update, tracker};

use crate::app::{App, Page};

#[derive(Default)]
pub struct Part {
    pub state: State,
}

impl ApprovalsHost for App {
    fn approvals(&self) -> &State {
        &self.approvals.state
    }
    fn approvals_mut(&mut self) -> &mut State {
        &mut self.approvals.state
    }
}

/// Swaps the text box for what waits, and back.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let here = (s.page == Page::Talk).then(|| (s.here().to_owned(), s.writing().directory.clone()));
    // Under the display's dialog nobody can read it, as in a window that is behind another.
    let focused = s.focused && !s.display.state.has_dialog();
    let on_screen = OnScreen { sessions: here.into_iter().collect(), focused };
    let Polled { changed, swapped } = ::approvals::poll(s, on_screen, tx);
    if swapped.is_empty() {
        return changed;
    }
    popup::dismiss(s, tx);
    if !focus(s, tx) {
        // The text box takes the keyboard back, and a thread has none.
        let writes = s.writes();
        s.writing_mut().edit.focused = writes;
    }
    true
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

pub fn shows_itself(s: &App, update: &Update) -> bool {
    ::approvals::shows_itself(s, update)
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    ::approvals::hear(s, update, tx);
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ::approvals::key(s, ev, tx)
}

/// Whether something stands in the text box's place in the open session.
pub fn waits(s: &App) -> bool {
    approvals::card(s, s.here(), &s.writing().directory).is_some()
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
        let mut app = App::new(Launch {
            agents,
            tracker: Box::new(::tracker::Nowhere::default()),
            directory: "/work".into(),
            conversation,
            start: false,
            kept,
        });
        app.attach(std::sync::Arc::new(|| {}));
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
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        // What was meant for the text box goes nowhere, and presses no button.
        [Key::Text("l".into()), Key::Text(" ".into()), Key::Enter].into_iter().for_each(|key| press(&mut drawn, key));
        assert_eq!(drawn.state.writing().edit.text, "Hel");
        assert!(!drawn.state.store.answering("per_ses_root"));
        event(&mut drawn, "permission.replied", serde_json::json!({"requestID": "per_ses_root"}));
        assert!(drawn.find("prompt").is_some() && drawn.find(CARD).is_none());
        press(&mut drawn, Key::Text("lo".into()));
        assert_eq!(drawn.state.writing().edit.text, "Hello");
        // From the card, Tab goes to its first button.
        event(
            &mut drawn,
            "permission.asked",
            serde_json::json!({"id": "per_next", "sessionID": ROOT,
            "action": "shell", "resources": ["ls"]}),
        );
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        press(&mut drawn, Key::Tab);
        press(&mut drawn, Key::Text(" ".into()));
        assert!(drawn.state.store.answering("per_next"));
    }

    #[test]
    fn a_click_counts_only_in_a_window_that_has_been_in_front_for_a_while() {
        let mut drawn = window();
        event(&mut drawn, "permission.asked", approval(ROOT));
        let click = |drawn: &mut Runtime<App>| {
            let (x, y) = drawn.find("once-per_ses_root").unwrap();
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            frame(drawn);
            drawn.state.store.answering("per_ses_root")
        };
        // It stood there for long, and the person comes back to the window, which the system tells the app.
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        drawn.window_focus(false);
        drawn.state.focused = false;
        frame(&mut drawn);
        drawn.window_focus(true);
        drawn.state.focused = true;
        frame(&mut drawn);
        assert!(!click(&mut drawn), "it only brought the window to the front");
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        assert!(click(&mut drawn), "it is the first click since then, but the card could be read before");
    }

    #[test]
    fn an_approval_that_came_behind_another_page_has_to_be_read_when_the_person_is_back() {
        let mut drawn = window();
        drawn.state.page = Page::Setup;
        frame(&mut drawn);
        event(&mut drawn, "permission.asked", approval(ROOT));
        assert!(drawn.find(CARD).is_none(), "it isn't on this page");
        [Key::Tab, Key::Text(" ".into()), Key::Enter].into_iter().for_each(|key| press(&mut drawn, key));
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        drawn.state.page = Page::Talk;
        frame(&mut drawn);
        let click = |drawn: &mut Runtime<App>| {
            let (x, y) = drawn.find("once-per_ses_root").expect("the card is here");
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            frame(drawn);
            drawn.state.store.answering("per_ses_root")
        };
        assert!(!click(&mut drawn), "nobody could read it yet");
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        assert!(click(&mut drawn));
    }

    /// A double click beside the dialog closes it, and must not answer what was under it.
    #[test]
    fn a_click_right_after_a_dialog_was_closed_does_not_count() {
        let mut drawn = window();
        event(&mut drawn, "permission.asked", approval(ROOT));
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        let item = types::Item::Asked { request: "per_ses_root".into(), path: "a.md".into() };
        drawn.update(|s, tx| super::super::display::show(s, item, host::Beside::Over, tx));
        frame(&mut drawn);
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        let click = |drawn: &mut Runtime<App>| {
            let (x, y) = drawn.find("once-per_ses_root").expect("the card is under it");
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            drawn.state.store.answering("per_ses_root")
        };
        assert!(!click(&mut drawn), "the dialog is over it");
        drawn.update(|s, tx| {
            super::super::display::key(s, &KeyEvent { key: Key::Escape, mods: rune::Mods::default() }, tx);
        });
        drawn.frame(0.1);
        assert!(!drawn.state.display.state.has_dialog());
        assert!(!click(&mut drawn), "the card has only just come back");
        frame(&mut drawn);
        assert!(!click(&mut drawn), "it wasn't there for half a second");
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        assert!(click(&mut drawn));
    }
}
