//! Each tab of the phone, on a small phone and with large text, drawn from the recorded conversation.

use std::collections::VecDeque;

use host::{Host as _, Place, Scene};
use look::Look;
use rune::Tx;
use types::recordings::{self, LIGHTHOUSE_COORDINATOR};
use types::tracker::{self as tracked, TaskState};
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
    /// What a test has it say later.
    pub later: std::rc::Rc<std::cell::RefCell<Vec<Update>>>,
    pub asked: std::rc::Rc<std::cell::RefCell<Vec<Command>>>,
    /// How many ids of sessions it gave out.
    made: std::cell::Cell<u32>,
}

impl Agents for Recorded {
    fn connect(&mut self, _: Waker) {}
    fn send(&mut self, command: Command) -> Ticket {
        self.asked.borrow_mut().push(command);
        Ticket(self.asked.borrow().len() as u64)
    }
    fn poll(&mut self) -> Vec<Update> {
        self.says.drain(..).chain(self.later.borrow_mut().drain(..)).collect()
    }
    fn session_id(&self) -> String {
        // No two are the same, as with a real one.
        self.made.set(self.made.get() + 1);
        match self.made.get() {
            1 => "ses_new".into(),
            nth => format!("ses_new_{nth}"),
        }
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

/// A page with this name, when no other one is open.
pub(crate) fn page(name: &str) -> (String, fn(&str) -> bool) {
    (name.to_owned(), |_| false)
}

/// A duel of the user with two attempts in these states, and what belongs to it.
fn duel(states: [TaskState; 2], choice: Option<tracked::Verdict>) -> Vec<tracked::Record> {
    use tracked::{Author, Content, Duel, Project, ProjectState, Task, sample};
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let task = |id: &str, state: TaskState| {
        let task = Task {
            project: "project_work".into(),
            issue: None,
            goal: "Make the lamp turn once every ten seconds, and stop it when the door is open.".into(),
            agent: None,
            model: None,
            permissions: None,
            place: types::agents::Place::Folder("/work".into()),
            check: String::new(),
            state,
            session: None,
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 1.0,
        };
        sample(id, Author::User, 1, Content::Task(Box::new(task)))
    };
    let duel = Duel {
        project: "project_work".into(),
        task: "task_lamp".into(),
        attempts: vec!["task_a".into(), "task_b".into()],
        kind_of_work: "tests".into(),
        choice,
    };
    vec![
        sample("project_work", Author::User, 1, Content::Project(is)),
        task("task_lamp", TaskState::Working),
        task("task_a", states[0]),
        task("task_b", states[1]),
        sample("duel_1", Author::User, 1, Content::Duel(duel)),
    ]
}

fn with_duel() -> App {
    let mut app = app(Tab::Home, 1.0);
    app.heard.records.apply(tracked::Update::All(duel([TaskState::Working, TaskState::NeedsUser], None)));
    app
}

fn app(tab: Tab, scale: f32) -> App {
    let mut app = App::new(
        Box::new(recorded()),
        Box::new(tracker::Nowhere::default()),
        Settings::default(),
        Box::new(Memory::default()),
        page("a"),
    );
    app.enlarge(scale);
    let mut tx = Tx::default();
    app.poll(0.0, &mut tx);
    app.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut tx);
    app.turn_to(tab, &mut tx);
    assert_eq!(app.problem, None);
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
        scene!("phone/duel", "A duel that runs, which is compared on the computer", USUAL, with_duel()),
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
    use crate::app::{GO_ON, Outcome, Question, STOP};
    use projects::ProjectsHost as _;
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
            let drawn = drawn(app(tab, scale), size);
            let options = A11yAuditOptions::new().min_target_size(look::size::TOUCH);
            // Rune also wants them that wide. The plan asks for the height only.
            let low = |issue: &rune::A11yIssue| {
                let size = issue.detail.strip_prefix("hit target ").and_then(|size| size.split_once('x'));
                let height = size.and_then(|(_, rest)| rest.split_once(' ')).map(|(height, _)| height);
                // The messages scroll, and are as high as what stands under them leaves.
                let scrolls = issue.key.as_ref().is_some_and(|key| key.starts_with("messages-"));
                !scrolls && height.is_some_and(|height| height.parse::<f32>().unwrap() < look::size::TOUCH)
            };
            let small: Vec<_> = drawn.a11y_audit_with(&options).into_iter().filter(low).collect();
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
        use approvals::ApprovalsHost as _;
        let recorded = recorded();
        let asked = recorded.asked.clone();
        let mut app = App::new(
            Box::new(recorded),
            Box::new(tracker::Nowhere::default()),
            Settings::default(),
            Box::new(Memory::default()),
            page("a"),
        );
        app.poll(0.0, &mut Tx::default());
        let mut drawn = drawn(app, USUAL);
        host::click(&mut drawn, &format!("waits-{}", recordings::approval().id));
        assert_eq!(drawn.state.place(), Place::Session(LIGHTHOUSE_COORDINATOR.into()));
        // The first click into a window that isn't in front only brings it there.
        drawn.window_focus(true);
        drawn.state.poll(0.5, &mut Tx::default());
        drawn.invalidate();
        drawn.frame(FRAME);
        // A touch right after the card came wasn't meant for it.
        host::click(&mut drawn, "once-per_waits");
        let answer = Command::Answer { request: "per_waits".into(), answer: types::Answer::Once };
        assert!(!asked.borrow().contains(&answer), "it was answered before it could be read");
        drawn.state.approvals_mut().shown_for(READ);
        // Away and back: what stands there has to be read again.
        for (tab, now) in [("tab-home", 1.0), ("tab-chat", 1.1)] {
            host::click(&mut drawn, tab);
            // As the app does before each frame.
            drawn.state.poll(now, &mut Tx::default());
        }
        host::click(&mut drawn, "once-per_waits");
        assert!(!asked.borrow().contains(&answer), "a touch meant for something else answered it");
        drawn.state.approvals_mut().shown_for(READ);
        host::click(&mut drawn, "once-per_waits");
        assert!(asked.borrow().contains(&answer), "{:?}", asked.borrow());
    }

    #[test]
    fn why_nobody_is_known_to_answer_stands_in_the_conversations_of_its_folder_only() {
        let of = |id: &str, directory: &str| {
            let session = types::Session { id: id.into(), directory: directory.into(), ..types::Session::default() };
            Update::Session(Box::new(session))
        };
        let unanswered = types::agents::Unanswered { why: vec!["Nobody.".into()], ..Default::default() };
        let why = Update::Unanswered { directory: "/other".into(), unanswered: Some(unanswered) };
        let told = vec![Update::Connected, of("ses_here", "/work"), of("ses_there", "/other"), why];
        let (mut app, _) = hears(told, Memory::default());
        app.poll(0.0, &mut Tx::default());
        assert!(app.chat_trouble("ses_here").is_empty());
        assert_eq!(app.chat_trouble("ses_there"), ["Nobody."]);
    }

    #[test]
    fn a_computer_without_a_conversation_is_said_and_not_waited_for() {
        let (mut app, _) = hears(vec![Update::Connected, Update::Waits(Waits::Known)], Memory::default());
        app.poll(0.0, &mut Tx::default());
        let mut waits = drawn(app, SMALL);
        assert!(host::words(&mut waits).contains("Loading the projects."));
        let told =
            vec![Update::Connected, Update::Waits(Waits::Known), Update::Projects(Vec::new()), Update::AllSessions];
        let (mut app, _) = hears(told, Memory::default());
        app.poll(0.0, &mut Tx::default());
        let mut drawn = drawn(app, SMALL);
        let words = host::words(&mut drawn);
        assert!(words.contains("Write the first message on the computer.") && !words.contains("Loading"), "{words}");
        let [x, _, wide, _] = drawn.presented("empty").unwrap().0;
        assert!(x >= 0.0 && x + wide <= SMALL.0, "it is cut off: from {x}, {wide} wide");
    }

    /// While nothing moves no frame is drawn, and the next thing that the app hears of can be a touch.
    #[test]
    fn time_goes_on_between_two_frames() {
        let mut app = app(Tab::Home, 1.0);
        app.poll(5.0, &mut Tx::default());
        let before = app.clock();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!((0.03..5.0).contains(&(app.clock() - before)), "{} after {before}", app.clock());
    }

    #[test]
    fn a_menu_opens_over_the_app() {
        let mut drawn = drawn(app(Tab::Projects, 1.0), SMALL);
        assert!(!host::words(&mut drawn).contains("Mute"));
        host::click(&mut drawn, "project-menu");
        run(&mut drawn, 5);
        assert!(host::words(&mut drawn).contains("New channel"), "{}", host::words(&mut drawn));
    }

    #[test]
    fn a_touch_that_wakes_the_phone_answers_nothing() {
        use approvals::ApprovalsHost as _;
        let recorded = recorded();
        let asked = recorded.asked.clone();
        let nowhere = Box::new(tracker::Nowhere::default());
        let mut app =
            App::new(Box::new(recorded), nowhere, Settings::default(), Box::new(Memory::default()), page("a"));
        app.poll(0.0, &mut Tx::default());
        app.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut Tx::default());
        let mut drawn = drawn(app, USUAL);
        drawn.window_focus(true);
        let see = |drawn: &mut rune::Runtime<App>, visible: bool| {
            drawn.state.see(visible);
            drawn.state.poll(0.5, &mut Tx::default());
            drawn.invalidate();
            drawn.frame(FRAME);
        };
        see(&mut drawn, true);
        drawn.state.approvals_mut().shown_for(READ);
        // The phone is locked and unlocked. The card may be another one than the user last saw.
        see(&mut drawn, false);
        see(&mut drawn, true);
        let answered = || asked.borrow().iter().any(|command| matches!(command, Command::Answer { .. }));
        host::click(&mut drawn, "once-per_waits");
        assert!(!answered(), "it was answered before it could be read");
        // Nor does what they write next press the button.
        drawn.state.approvals_mut().shown_for(READ);
        let space = rune::KeyEvent { key: rune::Key::Text(" ".into()), mods: rune::Mods::default() };
        drawn.key(space.clone());
        drawn.frame(FRAME);
        drawn.key_up(space);
        drawn.frame(FRAME);
        assert!(!answered(), "a space answered it");
        drawn.state.approvals_mut().shown_for(READ);
        host::click(&mut drawn, "once-per_waits");
        assert!(answered());
    }

    /// The second tap on a card hits what comes in its place.
    #[test]
    fn a_tap_right_after_a_card_went_opens_nothing_in_the_text_box() {
        use approvals::ApprovalsHost as _;
        use text_box::TextBoxHost as _;
        let nowhere = Box::new(tracker::Nowhere::default());
        let mut app =
            App::new(Box::new(recorded()), nowhere, Settings::default(), Box::new(Memory::default()), page("a"));
        app.poll(0.0, &mut Tx::default());
        app.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut Tx::default());
        let mut drawn = drawn(app, USUAL);
        let next = |drawn: &mut rune::Runtime<App>| {
            drawn.update(|s, tx| {
                s.poll(0.5, tx);
            });
            drawn.frame(FRAME);
        };
        drawn.window_focus(true);
        next(&mut drawn);
        drawn.state.approvals_mut().shown_for(READ);
        let waits: Vec<String> = drawn.state.store().requests().iter().map(|request| request.id.clone()).collect();
        for request in waits {
            drawn.state.know(Update::Answered(request));
        }
        next(&mut drawn);
        let button = format!("add-{LIGHTHOUSE_COORDINATOR}");
        let at = drawn.find(&button).expect("the text box is back");
        host::click(&mut drawn, &button);
        assert!(!text_box::is_open(drawn.state.text_box()));
        drawn.state.approvals_mut().shown_for(READ);
        next(&mut drawn);
        assert_eq!(drawn.find(&button), Some(at), "it glides nowhere");
        host::click(&mut drawn, &button);
        assert!(text_box::is_open(drawn.state.text_box()));
    }

    #[test]
    fn a_tap_right_after_a_question_came_does_not_answer_it() {
        use approvals::ApprovalsHost as _;
        let mut recorded = recorded();
        let question: types::Request = serde_json::from_value(serde_json::json!({
            "id": "frm_waits",
            "session": LIGHTHOUSE_COORDINATOR,
            "ask": { "questions": { "questions": [{ "key": "color", "title": "Color", "text": "Which?", "kind": "yes_no" }] } },
        }))
        .unwrap();
        recorded.says.retain(|update| !matches!(update, Update::Asked(_)));
        recorded.says.push_back(Update::Asked(question));
        let asked = recorded.asked.clone();
        let nowhere = Box::new(tracker::Nowhere::default());
        let mut app =
            App::new(Box::new(recorded), nowhere, Settings::default(), Box::new(Memory::default()), page("a"));
        app.poll(0.0, &mut Tx::default());
        app.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut Tx::default());
        let mut drawn = drawn(app, USUAL);
        drawn.window_focus(true);
        drawn.state.poll(0.1, &mut Tx::default());
        drawn.invalidate();
        drawn.frame(FRAME);
        let answered = || asked.borrow().iter().any(|command| matches!(command, Command::Answer { .. }));
        host::click(&mut drawn, "dismiss-frm_waits");
        assert!(!answered(), "it was answered before it could be read");
        drawn.state.approvals_mut().shown_for(READ);
        host::click(&mut drawn, "dismiss-frm_waits");
        assert!(answered(), "{:?}", asked.borrow());
    }

    const FRAME: f64 = 1.0 / 60.0;
    /// Long enough to read a card.
    const READ: std::time::Duration = std::time::Duration::from_secs(1);

    fn run(drawn: &mut rune::Runtime<App>, frames: usize) {
        for _ in 0..frames {
            drawn.frame(FRAME);
        }
    }

    /// The number on the tab says that something needs the user, so it can't lead to a list that doesn't have it.
    #[test]
    fn the_tab_of_home_leads_to_what_needs_the_user() {
        let mut drawn = drawn(with_duel(), (390.0, 4000.0));
        let is_front = |drawn: &mut rune::Runtime<App>| host::words(drawn).contains("Needs you");
        for leaves in [false, true] {
            assert!(is_front(&mut drawn));
            host::click(&mut drawn, "to-duels");
            run(&mut drawn, 60);
            assert!(!is_front(&mut drawn) && drawn.find("home-back").is_some());
            if leaves {
                host::click(&mut drawn, "tab-chat");
                run(&mut drawn, 60);
            }
            host::click(&mut drawn, "tab-home");
            run(&mut drawn, 60);
            assert!(drawn.find("home-back").is_none(), "after the chat: {leaves}");
        }
        assert!(is_front(&mut drawn));
    }

    #[test]
    fn a_note_can_be_closed_while_it_still_arrives_and_then_all_is_still() {
        for less in [false, true] {
            let mut drawn = drawn(app(Tab::Home, 1.0), USUAL);
            drawn.set_system_reduced_motion(less);
            run(&mut drawn, 60);
            drawn.state.say("The lamp is broken.".into());
            drawn.invalidate();
            run(&mut drawn, 3);
            assert!(host::words(&mut drawn).contains("The lamp is broken."));
            host::click(&mut drawn, "close-problem");
            assert_eq!(drawn.state.problem, None, "with less motion: {less}");
            let busy = (0..600).take_while(|_| drawn.frame(FRAME)).count();
            assert!(busy < 200, "it asked for {busy} frames");
        }
    }

    /// An app that hears `told` at its start, and what it asked.
    fn hears(told: Vec<Update>, keeper: Memory) -> (App, std::rc::Rc<std::cell::RefCell<Vec<Command>>>) {
        let recorded = Recorded { says: told.into(), ..Recorded::default() };
        let asked = recorded.asked.clone();
        (
            App::new(
                Box::new(recorded),
                Box::new(tracker::Nowhere::default()),
                Settings::default(),
                Box::new(keeper),
                page("a"),
            ),
            asked,
        )
    }

    #[test]
    fn a_notification_about_something_that_was_answered_says_so_after_a_while() {
        let told = vec![Update::Connected, Update::Waits(Waits::Known), Update::AllSessions];
        let (mut app, _) = hears(told, Memory::default());
        app.follow_address("#request/per_gone");
        let mut tx = Tx::default();
        app.poll(0.0, &mut tx);
        app.poll(9.0, &mut tx);
        assert_eq!(app.problem, None, "it may still come");
        app.poll(10.5, &mut tx);
        assert_eq!(app.problem.as_deref(), Some("This was answered already."));
    }

    /// A window that has these colors, how often it was asked, and whether it still has to answer.
    #[derive(Default)]
    struct Given {
        colors: std::collections::BTreeMap<String, u8>,
        asked: u32,
        answers: bool,
        /// What the program that delivers asks, how often it was looked for, and whether that brings anything.
        questions: Vec<Question>,
        looked: u32,
        there: bool,
        /// What the user answered, and what comes back for it.
        said: Vec<(String, String)>,
        answered: Vec<(String, Outcome)>,
    }

    fn question(id: &str) -> Question {
        let text = "\"Harbor\" and \"Lighthouse\" set each other to work 20 times within an hour.".into();
        let title = "Agents write to each other a lot".into();
        Question { id: id.into(), title, text, session: LIGHTHOUSE_COORDINATOR.into() }
    }

    #[derive(Clone, Default)]
    struct Gives(std::rc::Rc<std::cell::RefCell<Given>>);

    impl crate::app::Window for Gives {
        fn ask_for_colors(&mut self, _: rune::Waker) {
            let mut all = self.0.borrow_mut();
            (all.asked, all.answers) = (all.asked + 1, true);
        }
        fn colors(&mut self) -> Option<std::collections::BTreeMap<String, u8>> {
            let mut all = self.0.borrow_mut();
            std::mem::take(&mut all.answers).then(|| all.colors.clone())
        }
        fn ask_for_questions(&mut self, _: rune::Waker) {
            self.0.borrow_mut().looked += 1;
        }
        fn questions(&mut self) -> Option<Option<Vec<Question>>> {
            let all = self.0.borrow();
            Some(all.there.then(|| all.questions.clone()))
        }
        fn answer(&mut self, id: &str, answer: &str, _: rune::Waker) {
            self.0.borrow_mut().said.push((id.into(), answer.into()));
        }
        fn answered(&mut self) -> Vec<(String, Outcome)> {
            std::mem::take(&mut self.0.borrow_mut().answered)
        }
    }

    /// The question whether agents that write to each other a lot go on stands on Home until somebody answered it, and an
    /// answer that didn't get through can be given again.
    #[test]
    fn a_question_of_the_program_that_delivers_is_answered_on_home() {
        let window = Gives::default();
        let (mut app, _) = hears(vec![Update::Connected, Update::Waits(Waits::Known)], Memory::default());
        app.hear_from(Box::new(window.clone()));
        let mut tx = Tx::default();
        app.poll(0.0, &mut tx);
        assert_eq!(app.waiting().unwrap().known, ["request/"], "nobody knows what it asks");
        (window.0.borrow_mut().there, window.0.borrow_mut().questions) = (true, vec![question("q1"), question("q2")]);
        app.poll(0.1, &mut tx);
        let names = |app: &App| {
            let all = app.waiting().unwrap();
            assert_eq!((all.known, all.all), (vec!["request/", "talk/"], all.waits.len()));
            all.waits
        };
        assert_eq!(names(&app), ["talk/q1", "talk/q2"]);
        // The user picks an answer, and the next lists still have the question while it is on its way.
        projects::choose(&mut app, "q1", GO_ON);
        projects::choose(&mut app, "q1", STOP);
        app.poll(0.2, &mut tx);
        app.poll(0.3, &mut tx);
        projects::choose(&mut app, "q1", STOP);
        app.poll(0.4, &mut tx);
        assert_eq!(window.0.borrow().said, [("q1".into(), GO_ON.into())], "the first answer counts");
        // It didn't get through.
        window.0.borrow_mut().answered = vec![("q1".into(), Outcome::Failed("It isn't there.".into()))];
        app.poll(0.5, &mut tx);
        assert_eq!((app.problem.take().as_deref(), names(&app).len()), (Some("It isn't there."), 2));
        projects::choose(&mut app, "q1", STOP);
        app.poll(0.6, &mut tx);
        assert_eq!(window.0.borrow().said.last(), Some(&("q1".into(), STOP.into())));
        // Now it did, and a list from before that doesn't bring it back.
        window.0.borrow_mut().answered = vec![("q1".into(), Outcome::Heard)];
        app.poll(0.7, &mut tx);
        app.poll(0.8, &mut tx);
        assert_eq!((names(&app), app.problem.take()), (vec!["talk/q2".to_owned()], None));
        // The other one was answered on the computer, just before the user did here.
        window.0.borrow_mut().answered = vec![("q2".into(), Outcome::Late)];
        app.poll(0.9, &mut tx);
        assert_eq!((names(&app).len(), app.problem.take().as_deref()), (0, Some("This was answered already.")));
        // One that is answered there while nobody touches it here goes without a word.
        window.0.borrow_mut().questions = vec![question("q3")];
        app.poll(1.0, &mut tx);
        assert_eq!(names(&app), ["talk/q3"]);
        window.0.borrow_mut().questions.clear();
        app.poll(1.1, &mut tx);
        assert_eq!((names(&app).len(), app.problem.take()), (0, None));
    }

    #[test]
    fn questions_are_looked_for_while_the_app_is_open_only() {
        let window = Gives::default();
        let (mut app, _) = hears(vec![Update::Connected], Memory::default());
        app.hear_from(Box::new(window.clone()));
        let looked = |app: &mut App, now: f64| {
            app.poll(now, &mut Tx::default());
            window.0.borrow().looked
        };
        assert_eq!([0.0, 5.0, 9.9, 10.0, 15.0].map(|now| looked(&mut app, now)), [1, 1, 1, 2, 2]);
        app.see(false);
        assert_eq!(looked(&mut app, 60.0), 2);
        app.see(true);
        assert_eq!(looked(&mut app, 61.0), 3, "whoever comes back sees at once what waits");
    }

    #[test]
    fn a_project_has_the_color_that_the_window_gave_it() {
        let window = Gives::default();
        let mut app = App::new(
            Box::new(recorded()),
            Box::new(tracker::Nowhere::default()),
            Settings::default(),
            Box::new(Memory::default()),
            page("a"),
        );
        app.hear_from(Box::new(window.clone()));
        let asked = || window.0.borrow().asked;
        let strip = |app: &App| app.kept(projects::kept::PART).unwrap().clone();
        let mut tx = Tx::default();
        app.poll(0.0, &mut tx);
        let (own, homes) = (strip(&app), app.store().projects.order().to_vec());
        let home = homes.iter().find(|home| own["colors"][&**home].is_u64()).expect("the phone gave it one").clone();
        let other = (own["colors"][&home].as_u64().unwrap() as u8 + 1) % 8;
        assert_eq!(asked(), 1);
        // The window hears of a new project at the same time as the phone, and has no color for it yet.
        app.poll(1.0, &mut tx);
        assert_eq!((strip(&app), asked()), (own.clone(), 1), "the phone's own stays");
        window.0.borrow_mut().colors.insert(home.clone(), other);
        app.poll(4.0, &mut tx);
        assert_eq!(asked(), 1);
        app.poll(6.0, &mut tx);
        assert_eq!(asked(), 2);
        assert!(app.poll(7.0, &mut tx));
        let mut wanted = own;
        wanted["colors"][&home] = other.into();
        assert_eq!(strip(&app), wanted, "nothing else changed");
        // It isn't asked for ever about one that has none.
        app.poll(60.0, &mut tx);
        app.poll(120.0, &mut tx);
        assert_eq!(asked(), 2);
        assert_eq!(app.problem, None);
    }

    /// Writes in the open conversation of a page, which then ends. What the next page has, once it heard `told`.
    fn after_a_new_start(told: Vec<Update>) -> App {
        let keeper = Memory::default();
        let new = |name: &str, says: Vec<Update>| {
            let agents = Box::new(Recorded { says: says.into(), ..recorded() });
            let tracker = Box::new(tracker::Nowhere::default());
            App::new(agents, tracker, Settings::default(), Box::new(keeper.clone()), page(name))
        };
        let mut first = new("a", recorded().says.into());
        let mut tx = Tx::default();
        first.poll(0.0, &mut tx);
        first.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut tx);
        first.insert(LIGHTHOUSE_COORDINATOR, host::Insert::Text("Oil the hinges".into()), &mut tx);
        first.poll(0.1, &mut tx);
        // The phone ends it a moment after the user left it.
        first.see(false);
        drop(first);
        let mut next = new("b", told);
        next.follow_address(&format!("#session/{LIGHTHOUSE_COORDINATOR}"));
        (0..4).for_each(|at| _ = next.poll(f64::from(at) * 0.1, &mut tx));
        next
    }

    fn written(app: &App) -> String {
        use text_box::TextBoxHost as _;
        app.text_box()
            .draft(app.session().expect("one is open"))
            .map(|draft| draft.edit.text.clone())
            .unwrap_or_default()
    }

    #[test]
    fn what_was_written_is_there_after_a_new_start() {
        let app = after_a_new_start(recorded().says.into());
        assert_eq!((app.session(), &*written(&app)), (Some(LIGHTHOUSE_COORDINATOR), "Oil the hinges"));
        assert_eq!(app.problem, None);
    }

    #[test]
    fn the_words_of_a_conversation_that_was_deleted_go_on_in_a_new_one() {
        let gone = Update::Gone(LIGHTHOUSE_COORDINATOR.into());
        let name = recordings::store(&recordings::lighthouse()).session(LIGHTHOUSE_COORDINATOR).unwrap().title.clone();
        // While the app is open, and while it was closed: then nobody lists the conversation, and it is asked for.
        let all: Vec<Update> = recorded().says.into();
        let known = all.iter().cloned().chain([gone.clone()]).collect();
        let of_it =
            |update: &Update| matches!(update, Update::Session(session) if session.id == LIGHTHOUSE_COORDINATOR);
        let unlisted = all.into_iter().filter(|update| !of_it(update)).chain([gone]).collect();
        for told in [known, unlisted] {
            let app = after_a_new_start(told);
            assert_ne!(app.session(), Some(LIGHTHOUSE_COORDINATOR));
            assert_eq!((app.tab, &*written(&app)), (Tab::Chat, "Oil the hinges"));
            let said = app.chat_trouble(app.session().unwrap());
            assert!(said.iter().all(|said| !said.contains("deleted")), "the text box says it: {said:?}");
            assert_eq!(app.problem, None);
            let words = host::words(&mut drawn(app, USUAL));
            assert!(words.contains(&format!("These words were in #{name}, which was deleted.")), "{words}");
        }
    }

    /// The harness names a conversation a while after it began, and it can be deleted before that.
    #[test]
    fn words_of_a_conversation_that_had_no_name_yet_move_too() {
        let of = |title: &str| {
            let (id, title, directory) = ("ses_new_one".into(), title.into(), "/work".into());
            Update::Session(Box::new(types::Session { id, title, directory, created: 1, ..Default::default() }))
        };
        for (title, says) in [
            ("", "These words were in a conversation that was deleted."),
            ("Lamps", "These words were in #Lamps, which was deleted."),
        ] {
            let recorded = Recorded { says: recorded().says, ..Default::default() };
            let later = recorded.later.clone();
            let nowhere = Box::new(tracker::Nowhere::default());
            let mut app =
                App::new(Box::new(recorded), nowhere, Settings::default(), Box::new(Memory::default()), page("a"));
            let mut tx = Tx::default();
            app.poll(0.0, &mut tx);
            later.borrow_mut().push(of(""));
            app.poll(0.1, &mut tx);
            app.go(Place::Session("ses_new_one".into()), &mut tx);
            app.insert("ses_new_one", host::Insert::Text("Half a thought".into()), &mut tx);
            app.poll(0.2, &mut tx);
            // Its name and its end can come in one go.
            later.borrow_mut().extend([of(title), Update::Gone("ses_new_one".into())]);
            app.poll(0.3, &mut tx);
            assert_ne!(app.session(), Some("ses_new_one"));
            assert_eq!(written(&app), "Half a thought");
            let words = host::words(&mut drawn(app, USUAL));
            assert!(words.contains(says), "{words}");
        }
    }

    #[test]
    fn a_comment_that_is_being_written_moves_with_the_words_of_a_deleted_conversation() {
        let harness = recorded();
        let later = harness.later.clone();
        let records = Box::new(tracker::Nowhere::default());
        let mut app = App::new(Box::new(harness), records, Settings::default(), Box::new(Memory::default()), page("a"));
        let mut tx = Tx::default();
        app.poll(0.0, &mut tx);
        app.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut tx);
        let comment = |session: &str, text: &str| serde_json::json!({ "session": session, "path": "lamp.rs", "lines": [1, 2], "text": text });
        let comments = [comment(LIGHTHOUSE_COORDINATOR, "Brighter"), comment("ses_other", "Stays")];
        display::copies::take_over(&mut app, serde_json::json!({ "comments": comments })).unwrap();
        later.borrow_mut().push(Update::Gone(LIGHTHOUSE_COORDINATOR.into()));
        app.poll(1.0, &mut tx);
        assert!(written(&app).contains("lamp.rs:1-2: Brighter"), "{}", written(&app));
        assert_eq!(
            [LIGHTHOUSE_COORDINATOR, "ses_other"].map(|session| display::forget(&mut app, session).len()),
            [0, 1]
        );
    }

    /// The harness gives it back just before it says that the conversation is gone.
    #[test]
    fn a_message_that_nobody_read_moves_too_when_its_conversation_is_deleted() {
        let session = LIGHTHOUSE_COORDINATOR.to_owned();
        let why = types::Refusal::Failed("The conversation was deleted before the agent read it.".into());
        let (message, text) = ("msg_unread".to_owned(), "Also this".to_owned());
        let back = Update::NotSent { session: session.clone(), message, text, files: Vec::new(), why };
        let all: Vec<Update> = recorded().says.into();
        let app = after_a_new_start(all.into_iter().chain([back, Update::Gone(session)]).collect());
        assert_eq!(written(&app), "Oil the hinges");
        let mut drawn = drawn(app, USUAL);
        let words = host::words(&mut drawn);
        assert!(words.contains("Also this") && words.contains("before the agent read it"), "{words}");
    }

    /// The harness can say that it is gone before it says that it took the last message. The conversation was there all the
    /// same, so the words say where they were.
    #[test]
    fn words_say_where_they_were_although_the_harness_never_said_that_it_took_one() {
        let harness = recorded();
        let later = harness.later.clone();
        let records = Box::new(tracker::Nowhere::default());
        let mut app = App::new(Box::new(harness), records, Settings::default(), Box::new(Memory::default()), page("a"));
        let mut tx = Tx::default();
        app.poll(0.0, &mut tx);
        let session = LIGHTHOUSE_COORDINATOR.to_owned();
        let name = app.store().session(&session).unwrap().title.clone();
        app.go(Place::Session(session.clone()), &mut tx);
        app.insert(&session, host::Insert::Text("Half a thought".into()), &mut tx);
        app.poll(0.1, &mut tx);
        let why = types::Refusal::Failed("The conversation was deleted before the agent read it.".into());
        let (message, text) = ("msg_unread".to_owned(), "Also this".to_owned());
        let back = Update::NotSent { session: session.clone(), message, text, files: Vec::new(), why };
        later.borrow_mut().extend([back, Update::Gone(session)]);
        app.poll(0.2, &mut tx);
        assert_ne!(app.session(), Some(LIGHTHOUSE_COORDINATOR));
        let words = host::words(&mut drawn(app, USUAL));
        assert!(words.contains("Also this") && words.contains("Half a thought"), "{words}");
        assert!(words.contains(&format!("These words were in #{name}, which was deleted.")), "{words}");
    }

    /// A new conversation is on the server as soon as its first message is on the way. Whoever leaves it and comes back
    /// meanwhile still never saw it begin when that message is refused, and nobody deleted it.
    #[test]
    fn a_new_conversation_that_the_user_came_back_to_never_began_when_its_first_message_is_refused() {
        let harness = recorded();
        let later = harness.later.clone();
        let records = Box::new(tracker::Nowhere::default());
        let mut app = App::new(Box::new(harness), records, Settings::default(), Box::new(Memory::default()), page("a"));
        let mut tx = Tx::default();
        app.poll(0.0, &mut tx);
        let home = app.store().session(LIGHTHOUSE_COORDINATOR).unwrap().directory.clone();
        app.go(Place::New(home.clone()), &mut tx);
        let new = app.session().unwrap().to_owned();
        assert!(app.store().session(&new).is_none());
        app.insert(&new, host::Insert::Text("Paint the window".into()), &mut tx);
        let message = text_box::send(&mut app, &new, Default::default(), &mut tx).expect("there is something to send");
        app.poll(0.1, &mut tx);
        let (id, title, directory) = (new.clone(), String::new(), home);
        let made = types::Session { id, title, directory, created: 1, ..Default::default() };
        later.borrow_mut().push(Update::Session(Box::new(made)));
        app.poll(0.2, &mut tx);
        app.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut tx);
        app.poll(0.3, &mut tx);
        app.go(Place::Session(new.clone()), &mut tx);
        app.poll(0.4, &mut tx);
        let why = types::Refusal::Failed("No room for a window.".into());
        let text = "Paint the window".to_owned();
        let back = Update::NotSent { session: new.clone(), message, text, files: Vec::new(), why };
        later.borrow_mut().extend([back, Update::Gone(new)]);
        app.poll(0.5, &mut tx);
        let words = host::words(&mut drawn(app, USUAL));
        assert!(words.contains("Paint the window") && words.contains("No room for a window."), "{words}");
        assert!(!words.contains("deleted"), "{words}");
    }

    #[test]
    fn nothing_is_sent_for_what_is_only_remembered() {
        let store = recordings::store(&recordings::lighthouse());
        let known = crate::known::Known::of(&store, Some(LIGHTHOUSE_COORDINATOR), 1).write().unwrap();
        let mut keeper = Memory::default();
        crate::app::Keeper::write(&mut keeper, "known", &known).unwrap();
        let (mut app, asked) = hears(Vec::new(), keeper);
        let mut tx = Tx::default();
        app.poll(0.0, &mut tx);
        assert!(app.unreachable().unwrap().starts_with("Connecting…"));
        app.poll(0.5, &mut tx);
        assert_eq!(app.problem, None, "the user did nothing yet");
        app.go(Place::Session(LIGHTHOUSE_COORDINATOR.into()), &mut tx);
        assert_eq!(app.place(), Place::Session(LIGHTHOUSE_COORDINATOR.into()));
        app.send(Command::Stop { session: LIGHTHOUSE_COORDINATOR.into() });
        app.poll(1.0, &mut tx);
        assert!(asked.borrow().is_empty(), "{:?}", asked.borrow());
        assert!(app.problem.is_some());
    }

    #[test]
    fn what_only_the_computer_can_do_is_refused_with_the_reason() {
        let (mut app, asked) = hears(vec![Update::Connected], Memory::default());
        let write = Command::Write { directory: "/p".into(), path: "new.md".into(), text: "New".into(), from: None };
        let start = Command::StartTerminal { session: "ses_1".into(), name: "Sign in".into(), command: None };
        let git = Command::StartGit { directory: "/p".into() };
        app.poll(0.0, &mut Tx::default());
        assert!(app.problem.is_none());
        for (command, word) in [(write, "Files can't"), (start, "Terminals can't"), (git, "Git can't")] {
            app.send(command);
            app.poll(0.0, &mut Tx::default());
            assert!(app.problem.take().is_some_and(|why| why.starts_with(word)), "{word}");
        }
        // The programs on the computer see to the last one, and the phone may not know the newest setting.
        let gone_out = |command: &Command| {
            use Command::{GoOnAfterRestart, StartGit, StartTerminal, Write};
            matches!(command, Write { .. } | StartTerminal { .. } | StartGit { .. } | GoOnAfterRestart(_))
        };
        assert!(!asked.borrow().iter().any(gone_out), "{:?}", asked.borrow());
    }

    #[test]
    fn two_tabs_of_the_browser_keep_both_their_changes() {
        let keeper = Memory::default();
        let (mut one, _) = hears(Vec::new(), keeper.clone());
        let (mut other, _) = hears(Vec::new(), keeper.clone());
        one.keep("text-box", "a draft".into());
        other.keep(projects::PART, "an order".into());
        assert_eq!(one.again(), Some("an order".into()));
        let (next, _) = hears(Vec::new(), keeper);
        assert_eq!(next.kept("text-box"), Some(&"a draft".into()));
        assert_eq!(next.kept(projects::PART), Some(&"an order".into()));
    }

    #[test]
    fn a_draft_is_taken_over_by_one_tab_only() {
        use text_box::TextBoxHost as _;
        let keeper = Memory::default();
        let (mut one, _) = hears(Vec::new(), keeper.clone());
        let (mut other, _) = hears(Vec::new(), keeper);
        one.keep("text-box", serde_json::json!({ "draft": "Light the lamp" }));
        assert_eq!(other.take("text-box", |entries| entries.remove("draft")), Ok(Some("Light the lamp".into())));
        assert_eq!(one.take("text-box", |entries| entries.remove("draft")), Ok(None));
        one.keep("text-box", "broken".into());
        assert!(other.take("text-box", |_| ()).is_err());
    }

    /// Only the harness can say that a conversation is gone. While it doesn't answer, the app says that and waits on, until the
    /// user goes elsewhere. Whoever writes something by then stays where they are.
    #[test]
    fn a_conversation_opens_whenever_the_answer_about_it_comes() {
        const FAR: &str = "ses_far";
        let of = |id: &str| {
            Update::Session(Box::new(types::Session { id: id.into(), directory: "/work".into(), ..Default::default() }))
        };
        let waits = |does: &dyn Fn(&mut App, &mut Tx), answer: Update| {
            let first = [Update::Connected, of("ses_near"), Update::Waits(Waits::Known), Update::AllSessions];
            let recorded = Recorded { says: first.into_iter().collect(), ..Default::default() };
            let later = recorded.later.clone();
            let nowhere = Box::new(tracker::Nowhere::default());
            let mut app =
                App::new(Box::new(recorded), nowhere, Settings::default(), Box::new(Memory::default()), page("a"));
            let mut tx = Tx::default();
            app.poll(0.0, &mut tx);
            app.go(Place::Session("ses_near".into()), &mut tx);
            app.follow_address("#session/ses_far");
            app.poll(1.0, &mut tx);
            assert_eq!(app.problem, None);
            app.poll(12.0, &mut tx);
            assert_eq!(app.problem.as_deref(), Some(crate::app::NO_ANSWER));
            does(&mut app, &mut tx);
            app.poll(20.0, &mut tx);
            later.borrow_mut().push(answer);
            app.poll(21.0, &mut tx);
            (app.session().map(str::to_owned), app.tab, app.problem)
        };
        let near = || Some("ses_near".to_owned());
        assert_eq!(waits(&|_, _| {}, of(FAR)), (Some(FAR.into()), Tab::Chat, None));
        let gone = Some("This conversation isn't there any more.".into());
        assert_eq!(waits(&|_, _| {}, Update::Gone(FAR.into())), (near(), Tab::Chat, gone));
        assert_eq!(waits(&|app, tx| app.turn_to(Tab::Home, tx), of(FAR)), (near(), Tab::Home, None));
        let writes = |app: &mut App, tx: &mut Tx| app.insert("ses_near", host::Insert::Text("Paint".into()), tx);
        let there = Some("The conversation that you wanted to open is there now, under \"Projects\".".into());
        assert_eq!(waits(&writes, of(FAR)), (near(), Tab::Chat, there.clone()));
        let closes_and_writes = |app: &mut App, tx: &mut Tx| {
            app.problem = None;
            writes(app, tx);
        };
        assert_eq!(waits(&closes_and_writes, of(FAR)), (near(), Tab::Chat, there));
    }

    /// The older ones can take a while, or never load.
    #[test]
    fn projects_do_not_wait_for_the_older_conversations() {
        let of = |id: &str, directory: &str| {
            Update::Session(Box::new(types::Session {
                id: id.into(),
                directory: directory.into(),
                ..Default::default()
            }))
        };
        let first = [Update::Connected, Update::Projects(Vec::new()), of("ses_a", "/lamp"), Update::NewestSessions];
        let recorded = Recorded { says: first.into_iter().collect(), ..Default::default() };
        let later = recorded.later.clone();
        let nowhere = Box::new(tracker::Nowhere::default());
        let mut app =
            App::new(Box::new(recorded), nowhere, Settings::default(), Box::new(Memory::default()), page("a"));
        app.poll(0.0, &mut Tx::default());
        assert_eq!(app.heard.projects.order(), ["/lamp"]);
        later.borrow_mut().extend([of("ses_b", "/boat"), of("ses_c", "/bell"), of("ses_d", "/buoy")]);
        app.poll(1.0, &mut Tx::default());
        let mut order = app.heard.projects.order().to_vec();
        order.sort();
        assert_eq!(order, ["/bell", "/boat", "/buoy", "/lamp"]);
    }

    #[test]
    fn a_conversation_that_is_not_on_the_list_is_asked_for() {
        let told = || vec![Update::Connected, Update::Waits(Waits::Known), Update::AllSessions];
        let (mut app, asked) = hears(told(), Memory::default());
        let mut tx = Tx::default();
        app.follow_address("#session/ses_old");
        app.poll(0.0, &mut tx);
        app.poll(1.0, &mut tx);
        let looked_up = |command: &&Command| matches!(command, Command::LookUp { session } if session == "ses_old");
        assert_eq!(asked.borrow().iter().filter(looked_up).count(), 1, "{:?}", asked.borrow());

        let (mut app, _) = hears([told(), vec![Update::Gone("ses_old".into())]].concat(), Memory::default());
        app.follow_address("#session/ses_old");
        app.poll(0.0, &mut tx);
        assert_eq!(app.problem.as_deref(), Some("This conversation isn't there any more."));
    }

    /// The window's test of the same is `nothing_in_the_window_names_the_model_of_an_attempt`.
    #[test]
    fn nothing_on_the_phone_names_the_model_of_an_attempt() {
        let project = recordings::lighthouse().into_iter().find_map(|told| match told.update {
            Update::Session(session) if session.id == LIGHTHOUSE_COORDINATOR => {
                Some((session.project, session.directory))
            }
            _ => None,
        });
        let (project, directory) = project.expect("the recording has a coordinator");
        let model = types::ModelChoice { provider: "marsh".into(), id: "bittern-9".into(), effort: None };
        let attempt = types::Session {
            id: "ses_duel_a".into(),
            title: "Attempt A: Light it".into(),
            project,
            directory: directory.clone(),
            model: Some(model),
            cost: 7.77,
            created: 1,
            idle: Some(9),
            outcome: Some(types::Outcome::Succeeded),
            ..types::Session::default()
        };
        let mut harness = recorded();
        harness.says.push_back(Update::Session(Box::new(attempt)));
        let approval = types::Approval {
            action: "shell".into(),
            resources: vec!["echo by bittern-9 > lamp".into()],
            ..types::Approval::default()
        };
        let ask = types::Ask::Approval(approval);
        let request = types::Request { id: "per_a".into(), session: Some("ses_duel_a".into()), directory: None, ask };
        harness.says.push_back(Update::Asked(request));
        // The filter asks for it by itself, because a name in it would have to be hidden too.
        harness.says.push_back(Update::Catalog { directory, catalog: Ok(types::Catalog::default()) });
        let records = Box::new(tracker::Nowhere::default());
        let mut app = App::new(Box::new(harness), records, Settings::default(), Box::new(Memory::default()), page("a"));
        let mut tx = Tx::default();
        app.poll(0.0, &mut tx);
        let known = app.store().session("ses_duel_a").expect("it is in the store");
        assert_eq!((&known.model, known.cost, known.idle), (&None, 0.0, None));
        let mut shown = String::new();
        for place in [Place::Home, Place::Session("ses_duel_a".into())] {
            app.go(place, &mut tx);
            let mut drawn = drawn(app, (390.0, 4000.0));
            shown += &host::words(&mut drawn);
            app = drawn.state;
        }
        assert!(shown.contains("echo by [hidden] > lamp"), "{shown}");
        assert!(!shown.contains("bittern") && !shown.contains("marsh") && !shown.contains("7.77"), "{shown}");
    }

    /// Home says of a duel that it runs or waits, and a notification about it goes once it doesn't wait any more. Without the
    /// tracker nobody knows that.
    #[test]
    fn a_duel_stands_on_home_and_its_notifications_go_when_it_is_decided() {
        use TaskState::{Done, Failed, NeedsUser, Working};
        use types::tracker::Verdict;
        for (states, choice, words, waits) in [
            ([Working, Working], None, Some("working"), &[][..]),
            ([Working, NeedsUser], None, Some("Attempt B needs you"), &["duel/duel_1/B"]),
            ([Done, Failed], None, Some("Choose"), &["duel/duel_1"]),
            ([Done, Failed], Some(Verdict::Tie), None, &[]),
        ] {
            let mut harness = recorded();
            harness.says.push_back(Update::Waits(types::Waits::Known));
            let kept = Box::new(Memory::default());
            let mut app = App::new(
                Box::new(harness),
                Box::new(tracker::Nowhere::default()),
                Settings::default(),
                kept,
                page("a"),
            );
            let mut tx = Tx::default();
            app.poll(0.0, &mut tx);
            app.heard.records.offline = None;
            assert_eq!(app.waiting().unwrap().known, ["request/"], "no record came yet");
            app.heard.records.apply(types::tracker::Update::All(duel(states, choice)));
            let all = app.waiting().unwrap();
            assert_eq!(all.known, ["request/", "duel/", "task/"]);
            let duels: Vec<&String> = all.waits.iter().filter(|name| name.starts_with("duel/")).collect();
            assert_eq!(duels, waits);
            app.heard.records.apply(types::tracker::Update::Offline("It stopped.".into()));
            assert_eq!(app.waiting().unwrap().known, ["request/"]);
            app.heard.records.offline = None;
            app.go(Place::Home, &mut tx);
            let mut drawn = drawn(app, (390.0, 4000.0));
            let has_line = drawn.find("to-duels").is_some();
            assert_eq!(has_line, words.is_some());
            if has_line {
                host::click(&mut drawn, "to-duels");
            }
            let shown = host::words(&mut drawn);
            assert_eq!(shown.contains("compared and decided on the computer"), words.is_some(), "{shown}");
            assert!(words.is_none_or(|words| shown.lines().any(|line| line == words)), "{shown}");
            assert!(drawn.find("task-task_lamp").is_none(), "nobody starts what was given");
        }
    }

    /// A notification of a Worker's question goes once it was answered, or when a newer question takes its place.
    #[test]
    fn the_notification_of_a_question_goes_with_its_answer() {
        use types::tracker::{Asks, Author, Content, Event, Happened, Update as Tracked, sample};
        let mut harness = recorded();
        harness.says.push_back(Update::Waits(types::Waits::Known));
        let kept = Box::new(Memory::default());
        let mut app =
            App::new(Box::new(harness), Box::new(tracker::Nowhere::default()), Settings::default(), kept, page("a"));
        app.poll(0.0, &mut Tx::default());
        app.heard.records.offline = None;
        let worker = || Author::Agent("ses_w".into());
        let task = |state, at| {
            let mut record = duel([state, state], None).swap_remove(2);
            let Content::Task(task) = &mut record.content else { panic!("it is a task") };
            task.session = Some("ses_w".into());
            sample("task_1", worker(), at, record.content)
        };
        let asked = |id: &str, at| {
            let event = Event {
                project: "project_1".into(),
                task: Some("task_1".into()),
                who: worker(),
                what: Happened::Asked,
                text: "Which lamp?".into(),
                why: None,
                asks: Some(Asks::Answer),
                leads_to: None,
                at,
            };
            sample(id, worker(), at, Content::Event(event))
        };
        let mut hear = |record: types::tracker::Record| {
            app.heard.records.apply(Tracked::Record(Box::new(record)));
            let all = app.waiting().unwrap();
            assert!(all.known.contains(&"task/"));
            all.waits.into_iter().filter(|name| name.starts_with("task/")).collect::<Vec<_>>()
        };
        assert_eq!(hear(task(TaskState::NeedsUser, 1)), [""; 0]);
        assert_eq!(hear(asked("event_1", 2)), ["task/event_1"]);
        assert_eq!(hear(asked("event_2", 3)), ["task/event_2"]);
        assert_eq!(hear(task(TaskState::Working, 4)), [""; 0]);
    }

    /// The number on "Home", the one on its icon beside the projects and the one on the app's icon are how many stand in its
    /// list, whatever waits. The window counts with the same function.
    #[test]
    fn whatever_waits_is_listed_on_home_and_counted_everywhere() {
        use text_box::TextBoxHost as _;
        use tracked::{Asks, Author, Content, Event, Happened, Record, sample};
        const COORDINATOR: &str = "ses_boss";
        const WORKER: &str = "ses_worker";
        let session = |id: &str, parent: Option<&str>| types::Session {
            id: id.into(),
            parent: parent.map(str::to_owned),
            title: id.into(),
            directory: "/work".into(),
            created: 1,
            ..Default::default()
        };
        let later: std::rc::Rc<std::cell::RefCell<Vec<Update>>> = Default::default();
        let hears = |app: &mut App, update: Update| {
            later.borrow_mut().push(update);
            app.poll(0.1, &mut Tx::default());
        };
        let keeps = |app: &mut App, record: Record| app.heard.records.apply(tracked::Update::Record(Box::new(record)));
        let halts = |app: &mut App, id: &str, why: types::Halt| {
            let halted = Some(types::Halted { why, until: None });
            hears(app, Update::Session(Box::new(types::Session { halted, ..session(id, Some(COORDINATOR)) })));
        };
        let request = |id: &str, session: &str, reason: &str| {
            let types::Ask::Approval(asks) = recordings::approval().ask else { panic!("it is an approval") };
            let ask = types::Ask::Approval(types::Approval { message: reason.into(), ..asks });
            Update::Asked(types::Request { id: id.into(), session: Some(session.into()), directory: None, ask })
        };
        // A task that needs the user, and what its Worker asked.
        let task = |app: &mut App, id: &str, worker: Option<&str>, asks: Option<Asks>, why: &str| {
            let mut record = duel([TaskState::NeedsUser; 2], None).swap_remove(1);
            let Content::Task(task) = &mut record.content else { panic!("it is a task") };
            (task.state, task.session) = (TaskState::NeedsUser, worker.map(str::to_owned));
            keeps(app, Record { id: id.into(), ..record });
            let by = Author::Agent(worker.unwrap_or(COORDINATOR).into());
            let event = Event {
                project: "project_work".into(),
                task: Some(id.into()),
                who: by.clone(),
                what: Happened::Asked,
                text: "Shall it go on?".into(),
                why: Some(why.into()),
                asks,
                leads_to: None,
                at: 2,
            };
            keeps(app, sample(&format!("event_{id}"), by, 2, Content::Event(event)));
        };
        let week = || {
            types::Halt::UsedUp(types::UsedUp { provider: "Family".into(), limit: Some("Week".into()), renews: None })
        };
        let held: serde_json::Value = serde_json::from_str(include_str!("../../../format/held.json")).unwrap();
        let held = held["begins"].as_str().unwrap();

        type Change<'a> = Box<dyn Fn(&mut App) + 'a>;
        let kinds: Vec<(&str, Change, usize, &str)> = vec![
            ("a request", Box::new(|app| hears(app, request("per_one", COORDINATOR, ""))), 1, "git push origin lamp"),
            (
                "one limit in two threads",
                Box::new(|app| ["ses_a", "ses_b"].iter().for_each(|id| halts(app, id, week()))),
                1,
                "2 threads stopped",
            ),
            (
                "a restart",
                Box::new(|app| halts(app, "ses_c", types::Halt::Restart)),
                1,
                "Stopped by a restart. Open it to continue.",
            ),
            (
                "a task to agree to",
                Box::new(|app| task(app, "task_word", None, None, "It gives more than you said.")),
                1,
                "It gives more than you said.",
            ),
            (
                "a task whose Worker asked",
                Box::new(|app| {
                    hears(app, Update::Session(Box::new(session("ses_asks", Some(COORDINATOR)))));
                    task(app, "task_talk", Some("ses_asks"), Some(Asks::Answer), "Which lamp shall it be?");
                }),
                1,
                "Which lamp shall it be?",
            ),
            (
                "a Worker that is held back, with the approval that its card stands for",
                Box::new(|app| {
                    task(app, "task_held", Some(WORKER), Some(Asks::GoOn), "This task gives everything.");
                    hears(app, request("per_held", WORKER, held));
                }),
                1,
                "This task gives everything.",
            ),
            (
                "words of a conversation that was deleted",
                Box::new(|app| {
                    hears(app, Update::Session(Box::new(session("ses_gone", None))));
                    let mut draft = text_box::Draft::new("ses_gone".into(), "/work".into());
                    draft.edit.text = "Paint it blue.".into();
                    app.text_box_mut().insert(draft);
                    hears(app, Update::Gone("ses_gone".into()));
                }),
                1,
                "Paint it blue.",
            ),
            (
                "a question of the program that delivers",
                Box::new(|app| {
                    let window = Gives::default();
                    (window.0.borrow_mut().there, window.0.borrow_mut().questions) = (true, vec![question("q1")]);
                    app.hear_from(Box::new(window));
                    app.poll(0.1, &mut Tx::default());
                }),
                1,
                "set each other to work 20 times",
            ),
            (
                "a duel in which the user chooses",
                Box::new(|app| {
                    for record in duel([TaskState::Done, TaskState::Failed], None) {
                        keeps(app, record);
                    }
                }),
                1,
                "All attempts have finished. Choose the best one",
            ),
        ];
        let quiet = || {
            let mut harness = Recorded { later: later.clone(), ..Default::default() };
            harness.says.extend([
                Update::Connected,
                Update::Session(Box::new(session(COORDINATOR, None))),
                Update::Session(Box::new(session(WORKER, Some(COORDINATOR)))),
                Update::Projects(vec![types::Project {
                    id: "prj".into(),
                    name: "work".into(),
                    directory: "/work".into(),
                    ..Default::default()
                }]),
                Update::Waits(Waits::Known),
                Update::AllSessions,
            ]);
            let (kept, nowhere) = (Box::new(Memory::default()), Box::new(tracker::Nowhere::default()));
            let mut app = App::new(Box::new(harness), nowhere, Settings::default(), kept, page("a"));
            app.poll(0.0, &mut Tx::default());
            app.heard.records.offline = None;
            keeps(&mut app, duel([TaskState::Working; 2], None).swap_remove(0));
            app
        };
        let check = |mut app: App, number: usize, says: &[&str], kind: &str| {
            app.go(Place::Home, &mut Tx::default());
            let onto_icon = app.waiting().expect("all is known").all;
            assert_eq!(onto_icon, number, "{kind}: on the app's icon");
            let mut drawn = drawn(app, (390.0, 6000.0));
            let shown = host::words(&mut drawn);
            for says in says {
                assert!(shown.contains(says), "{kind}: {says} in {shown}");
            }
            assert_eq!(shown.contains("Nothing needs you."), number == 0, "{kind}: {shown}");
            // The numbers after "Home", from top to bottom.
            let numbers = |drawn: &mut rune::Runtime<App>| -> Vec<usize> {
                let words = host::words(drawn);
                let digits = |line: &str| line.chars().filter(char::is_ascii_digit).collect::<String>();
                let named = words.lines().filter(|line| line.starts_with("Home"));
                named.map(|line| digits(line).parse().unwrap_or(0)).collect()
            };
            assert_eq!(numbers(&mut drawn), [number], "{kind}: on the tab");
            host::click(&mut drawn, "tab-projects");
            assert_eq!(numbers(&mut drawn), [number; 2], "{kind}: beside the projects, and on the tab");
        };
        check(quiet(), 0, &[], "nothing");
        for (kind, change, number, says) in &kinds {
            let mut app = quiet();
            change(&mut app);
            check(app, *number, &[says], kind);
        }
        let mut app = quiet();
        kinds.iter().for_each(|(_, change, ..)| change(&mut app));
        let says: Vec<&str> = kinds.iter().map(|(.., says)| *says).collect();
        check(app, kinds.iter().map(|(_, _, number, _)| number).sum(), &says, "all of it");
    }

    /// While nobody knows all that waits, the tab says so in the words of the window.
    #[test]
    fn the_tab_says_that_something_may_wait_while_nobody_knows() {
        let tab = |waits: Waits, asks: bool| {
            let told = [Update::Connected, Update::Projects(Vec::new()), Update::AllSessions, Update::Waits(waits)];
            let asked = asks.then(|| Update::Asked(recordings::approval()));
            let (mut app, _) = hears(told.into_iter().chain(asked).collect(), Memory::default());
            app.poll(0.0, &mut Tx::default());
            app.heard.records.offline = None;
            app.heard.records.apply(tracked::Update::All(vec![duel([TaskState::Working; 2], None).swap_remove(0)]));
            let words = host::words(&mut drawn(app, SMALL));
            words.lines().rfind(|line| line.starts_with("Home")).unwrap().to_owned()
        };
        assert_eq!(tab(Waits::Known, false), "Home");
        assert_eq!(tab(Waits::Known, true), "Home, 1 needs you");
        for waits in [Waits::Unknown, Waits::Unsure] {
            assert_eq!(tab(waits, false), "Home, something may need you");
            assert_eq!(tab(waits, true), "Home, 1 or more need you");
        }
    }
}
