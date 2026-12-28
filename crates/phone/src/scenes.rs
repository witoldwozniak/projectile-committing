//! Each tab of the phone, on a small phone and with large text, drawn from the recorded conversation.

use std::collections::VecDeque;

use host::{Host as _, Place, Scene};
use look::Look;
use rune::Tx;
use types::recordings::{self, LIGHTHOUSE_COORDINATOR};
use types::{Agents, Command, Settings, Ticket, Update, Waits, Waker};

use crate::app::{App, Memory, Tab};
use crate::view::view;

/// The smallest iPhone that runs a browser that can do this.
const SMALL: (f32, f32) = (320.0, 568.0);
const USUAL: (f32, f32) = (390.0, 844.0);
/// What the larger text sizes of a phone come to.
const LARGE: f32 = 1.4;

/// A harness that says what a recording has, and writes down what it is asked.
#[derive(Default)]
pub(crate) struct Recorded {
    pub says: VecDeque<Update>,
    pub asked: std::rc::Rc<std::cell::RefCell<Vec<Command>>>,
}

impl Agents for Recorded {
    fn connect(&mut self, _: Waker) {}
    fn send(&mut self, command: Command) -> Ticket {
        self.asked.borrow_mut().push(command);
        Ticket(self.asked.borrow().len() as u64)
    }
    fn poll(&mut self) -> Vec<Update> {
        self.says.drain(..).collect()
    }
    fn session_id(&self) -> String {
        "ses_new".into()
    }
    fn message_id(&self) -> String {
        format!("msg_{}", self.asked.borrow().len())
    }
}

/// The whole recording, with an approval that still waits.
pub(crate) fn recorded() -> Recorded {
    let told = recordings::lighthouse().into_iter().map(|told| told.update);
    let more = [Update::Asked(recordings::approval()), Update::Waits(Waits::Known), Update::AllSessions];
    Recorded { says: std::iter::once(Update::Connected).chain(told).chain(more).collect(), ..Recorded::default() }
}

fn app(tab: Tab, scale: f32) -> App {
    let mut app = App::new(Box::new(recorded()), Settings::default(), Box::new(Memory::default()));
    app.enlarge(scale);
    let mut tx = Tx::default();
    app.poll(0.0, &mut tx);
    app.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut tx);
    app.turn_to(tab, &mut tx);
    app
}

fn away() -> App {
    let mut app = app(Tab::Home, 1.0);
    app.hear_for_scenes(Update::Offline("gone".into()));
    app
}

pub fn scenes() -> Vec<Scene> {
    macro_rules! scene {
        ($name:literal, $about:literal, $size:expr, $app:expr) => {
            Scene::new($name, $about, $size, |look| in_look_of($app, look), view)
        };
    }
    vec![
        scene!("phone/home", "What waits for the user", USUAL, app(Tab::Home, 1.0)),
        scene!("phone/projects", "The projects and the channels of one", USUAL, app(Tab::Projects, 1.0)),
        scene!("phone/chat", "A conversation in which something waits", USUAL, app(Tab::Chat, 1.0)),
        scene!("phone/home-small", "The same on a small phone", SMALL, app(Tab::Home, 1.0)),
        scene!("phone/projects-small", "The same on a small phone", SMALL, app(Tab::Projects, 1.0)),
        scene!("phone/chat-small", "The same on a small phone", SMALL, app(Tab::Chat, 1.0)),
        scene!("phone/home-large", "The same with large text", USUAL, app(Tab::Home, LARGE)),
        scene!("phone/projects-large", "The same with large text", USUAL, app(Tab::Projects, LARGE)),
        scene!("phone/chat-large", "The same with large text", USUAL, app(Tab::Chat, LARGE)),
        scene!("phone/away", "Without a connection to the computer", USUAL, away()),
    ]
}

fn in_look_of(mut app: App, look: Look) -> App {
    app.look = look.for_touch();
    app
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::A11yAuditOptions;

    fn drawn(app: App, size: (f32, f32)) -> rune::Runtime<App> {
        host::draw(in_look_of(app, Look::dark()), size, view)
    }

    #[test]
    fn whatever_a_finger_touches_is_large_enough() {
        for (tab, scale, size) in [Tab::Home, Tab::Projects, Tab::Chat]
            .into_iter()
            .flat_map(|tab| [(tab, 1.0, SMALL), (tab, 1.0, USUAL), (tab, LARGE, USUAL)])
        {
            let mut drawn = drawn(app(tab, scale), size);
            let options = A11yAuditOptions::new().min_target_size(look::size::TOUCH);
            let small: Vec<String> = drawn
                .a11y_audit_with(&options)
                .into_iter()
                .map(|issue| format!("{issue:?}"))
                .filter(|issue| issue.contains("Target"))
                .collect();
            assert!(small.is_empty(), "{tab:?} at {scale} on {size:?}: {small:#?}");
        }
    }

    #[test]
    fn the_tabs_lead_to_their_columns() {
        let mut drawn = drawn(app(Tab::Home, 1.0), SMALL);
        assert!(host::words(&mut drawn).contains("git push origin lamp"));
        host::click(&mut drawn, "tab-projects");
        assert_eq!(drawn.state.tab, Tab::Projects);
        host::click(&mut drawn, "tab-chat");
        assert_eq!(drawn.state.place(), Place::Session(LIGHTHOUSE_COORDINATOR.into()));
    }

    #[test]
    fn what_waits_leads_to_where_it_is_answered() {
        let recorded = recorded();
        let asked = recorded.asked.clone();
        let mut app = App::new(Box::new(recorded), Settings::default(), Box::new(Memory::default()));
        app.poll(0.0, &mut Tx::default());
        let mut drawn = drawn(app, USUAL);
        host::click(&mut drawn, &format!("waits-{}", recordings::approval().id));
        assert_eq!(drawn.state.place(), Place::Session(LIGHTHOUSE_COORDINATOR.into()));
        host::click(&mut drawn, "once-per_waits");
        let answer = Command::Answer { request: "per_waits".into(), answer: types::Answer::Once };
        assert!(asked.borrow().contains(&answer), "{:?}", asked.borrow());
    }
}
