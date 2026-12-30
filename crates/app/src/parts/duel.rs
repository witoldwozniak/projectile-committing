//! The "Duel" part in the window.

use duel::{DuelHost, State};
use host::{Beside, Host as _, Place};
use rune::Tx;
use types::{Blind, Item};

use crate::app::{App, Page};

impl DuelHost for App {
    fn duels(&self) -> &State {
        &self.duels
    }
    fn duels_mut(&mut self) -> &mut State {
        &mut self.duels
    }
    fn blind(&self) -> &Blind {
        &self.blind
    }
    fn open_duel(&mut self, duel: &str, home: &str, tx: &mut Tx) {
        let item = Item::Duel { duel: duel.to_owned() };
        if self.page != Page::Talk {
            // It belongs beside the conversation in which its project is talked about.
            let first = || self.store.conversations(home).into_iter().next();
            let Some(session) = self.store.coordinator(home).or_else(first).map(|session| session.id.clone()) else {
                // The project has none, and a dialog needs none.
                return self.show(item, Beside::Over, tx);
            };
            self.go(Place::Session(session), tx);
        }
        self.show(item, Beside::Tab, tx);
    }
    fn compare_duel(&mut self, duel: &str, tx: &mut Tx) {
        self.show(Item::Duel { duel: duel.to_owned() }, Beside::Over, tx);
    }
    fn is_whole(&self, duel: &str) -> bool {
        self.display.state.shows_whole(duel)
    }
    fn project(&self) -> Option<String> {
        (self.page != Page::Start).then(|| self.home().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use opencode::testing::{Asked, Incoming, session};
    use rune::{AppSpec, Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;
    use types::tracker::{Author, Content, Duel, Project, ProjectState, Record, Task, Update, sample};

    use super::*;
    use crate::kept::Kept;
    use crate::launch::{Conversation, Launch};

    const HERE: &str = "ses_here";
    const SIZE: (f32, f32) = (1400.0, 900.0);

    /// The whole window, as it runs, on a conversation with a duel of three beside it. Each attempt is in this state.
    fn window(state: &str) -> (Runtime<App>, Asked) {
        let (agents, asked) = opencode::testing::opencode();
        let mut app = App::new(Launch {
            agents,
            tracker: Box::new(::tracker::Nowhere::default()),
            directory: "/work".into(),
            conversation: Conversation::Open(HERE.into()),
            by_chance: false,
            start: false,
            kept: Kept::read(crate::kept::tests::nowhere()).unwrap(),
        });
        app.attach(std::sync::Arc::new(|| {}));
        app.agents.hear_info(session(HERE, None, "/work", 1));
        app.agents.hear_info(session("ses_task_a", None, "/work", 2));
        app.agents.hear(Incoming::Messages { session: HERE.into(), messages: Vec::new() });
        app.store.records.apply(Update::All(records(state)));
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            on_key: Some(App::key),
            ..AppSpec::new("test", SIZE, || unreachable!("the state is made above"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(SIZE, Env::new(true, 1.0));
        drawn.on_key = Some(crate::on_key);
        drawn.poll = Some(App::poll);
        drawn.window_focus(true);
        drawn.state.focused = true;
        frames(&mut drawn);
        let tab = json!({"id": "1", "item": {"kind": "duel", "duel": "duel_lamp"}, "by": "user", "shown": 1});
        let sides = json!([{"open": "1", "tabs": [tab]}]);
        let canvas = json!({"revision": 1, "next": 2, "sides": sides, "front": 0, "ratio": 0.5});
        let data = json!({"sessionID": HERE, "session": HERE, "canvas": canvas});
        drawn.state.agents.hear_event("rpc.command-center.canvas.changed", &data);
        frames(&mut drawn);
        asked.take(&drawn.state.agents);
        (drawn, asked)
    }

    fn records(state: &str) -> Vec<Record> {
        let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
        let task = |id: &str| {
            // Whoever asks has begun.
            let session = (state == "needs_user").then(|| format!("ses_{id}"));
            let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
                "place": {"folder": "/work"}, "check": "", "state": state, "session": session, "position": 1.0}))
            .unwrap();
            sample(id, Author::User, 1, Content::Task(Box::new(task)))
        };
        let attempts = ["task_a", "task_b", "task_c"];
        let duel = Duel {
            project: "project_work".into(),
            task: "task_lamp".into(),
            attempts: attempts.map(str::to_owned).to_vec(),
            kind_of_work: "bug".into(),
            choice: None,
        };
        let mut all = vec![
            sample("project_work", Author::User, 1, Content::Project(is)),
            sample("duel_lamp", Author::User, 1, Content::Duel(duel)),
            task("task_lamp"),
        ];
        all.extend(attempts.map(task));
        all
    }

    /// Longer than it takes to read a question.
    fn frames(drawn: &mut Runtime<App>) {
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    }

    fn press(drawn: &mut Runtime<App>, key: Key) {
        let key = KeyEvent { key, mods: Mods::NONE };
        drawn.key(key.clone());
        drawn.key_up(key);
        frames(drawn);
    }

    fn on(drawn: &Runtime<App>) -> String {
        let all = drawn.elements();
        let on = all.iter().find(|one| one.focused && !one.exiting);
        on.map(|one| one.path.rsplit('/').next().unwrap_or_default().to_owned()).unwrap_or_default()
    }

    /// The second Enter was meant for the question that the first one brought up. It went to the text box, and sent what
    /// was being written there.
    #[test]
    fn two_enters_on_a_choice_send_no_message_and_choose_nothing() {
        let all = [("done", "duel-tie"), ("done", "duel-none"), ("done", "duel-best-B"), ("working", "duel-give-up")];
        for (state, button) in all {
            let (mut drawn, asked) = window(state);
            press(&mut drawn, Key::Text("Not finished ".into()));
            let draft = |drawn: &Runtime<App>| drawn.state.text_box.state.draft(HERE).unwrap().edit.text.clone();
            assert_eq!(draft(&drawn), "Not finished ");
            drawn.update(move |_, tx| tx.focus(button, true));
            frames(&mut drawn);
            std::thread::sleep(std::time::Duration::from_millis(600));
            frames(&mut drawn);
            press(&mut drawn, Key::Enter);
            assert!(drawn.find("duel-sure").is_some(), "{button} asks first");
            assert_eq!(on(&drawn), "duel-back", "{button}");
            press(&mut drawn, Key::Enter);
            assert!(drawn.find("duel-sure").is_none(), "that was \"Back\"");
            assert_eq!(on(&drawn), button);
            press(&mut drawn, Key::Enter);
            press(&mut drawn, Key::Text("x".into()));
            assert_eq!(draft(&drawn), "Not finished ");
            let sent = asked.take(&drawn.state.agents);
            assert!(!sent.iter().any(|sent| sent.starts_with("send")), "{sent:?}");
        }
    }

    /// The question goes when the tracker has the choice, and nothing has the keyboard then.
    #[test]
    fn after_the_choice_enter_sends_nothing_and_no_letter_goes_into_the_message() {
        let (mut drawn, asked) = window("done");
        press(&mut drawn, Key::Text("Not ".into()));
        drawn.update(|_, tx| tx.focus("duel-tie", true));
        std::thread::sleep(std::time::Duration::from_millis(600));
        frames(&mut drawn);
        press(&mut drawn, Key::Enter);
        std::thread::sleep(std::time::Duration::from_millis(600));
        press(&mut drawn, Key::Tab);
        assert_eq!(on(&drawn), "duel-sure");
        press(&mut drawn, Key::Enter);
        let duel = drawn.state.store.records.get("duel_lamp").unwrap().clone();
        let Content::Duel(known) = duel.content else { panic!() };
        let content = Content::Duel(Duel { choice: Some(types::tracker::Verdict::Tie), ..known });
        let duel = Record { revision: duel.revision + 1, content, ..duel };
        drawn.update(move |s, _| s.store.records.apply(Update::Record(Box::new(duel))));
        frames(&mut drawn);
        assert!(drawn.find("duel-sure").is_none() && drawn.find("duel-tie").is_none());
        press(&mut drawn, Key::Enter);
        press(&mut drawn, Key::Enter);
        // The button was on the display, so what they type then isn't for the message until they click there.
        press(&mut drawn, Key::Text("x".into()));
        host::click(&mut drawn, &format!("text-box-{HERE}/prompt"));
        press(&mut drawn, Key::Text("fin".into()));
        assert_eq!(drawn.state.text_box.state.draft(HERE).unwrap().edit.text, "Not fin");
        let sent = asked.take(&drawn.state.agents);
        assert!(!sent.iter().any(|sent| sent.starts_with("send")), "{sent:?}");
    }

    /// With Enter in the field itself, and with the button by key and by mouse. The field goes when the agent has the answer and works on.
    #[test]
    fn a_second_enter_after_an_answer_sends_no_message() {
        for how in ["in the field", "on the button", "with the mouse"] {
            let (mut drawn, asked) = window("needs_user");
            press(&mut drawn, Key::Text("Not ".into()));
            host::click(&mut drawn, "duel-answer-task_a");
            frames(&mut drawn);
            press(&mut drawn, Key::Text("red".into()));
            if how == "on the button" {
                drawn.update(|_, tx| tx.focus("duel-send-task_a", true));
                frames(&mut drawn);
            }
            if how == "with the mouse" {
                host::click(&mut drawn, "duel-send-task_a");
                frames(&mut drawn);
            } else {
                press(&mut drawn, Key::Enter);
            }
            let sent = |drawn: &Runtime<App>| {
                asked
                    .take(&drawn.state.agents)
                    .into_iter()
                    .filter(|asked| asked.starts_with("send"))
                    .collect::<Vec<_>>()
            };
            assert_eq!(sent(&drawn), ["send ses_task_a"], "{how}");
            // It isn't gone yet.
            press(&mut drawn, Key::Enter);
            let works = records("working").into_iter().find(|record| record.id == "task_a").unwrap();
            let works = Record { revision: works.revision + 1, ..works };
            drawn.update(move |s, _| s.store.records.apply(Update::Record(Box::new(works))));
            frames(&mut drawn);
            assert!(drawn.find("duel-answer-task_a").is_none());
            press(&mut drawn, Key::Enter);
            press(&mut drawn, Key::Enter);
            // The field was on the display, so what they type then isn't for the message until they click there.
            press(&mut drawn, Key::Text("x".into()));
            host::click(&mut drawn, &format!("text-box-{HERE}/prompt"));
            press(&mut drawn, Key::Text("finished".into()));
            assert_eq!(drawn.state.text_box.state.draft(HERE).unwrap().edit.text, "Not finished", "{how}");
            assert_eq!(sent(&drawn), [""; 0], "{how}");
        }
    }

    fn wide(drawn: &Runtime<App>) -> Option<f32> {
        drawn.presented("over").map(|([_, _, wide, _], _)| wide)
    }

    /// With a tab's room three attempts are cut off.
    #[test]
    fn what_came_out_is_compared_on_the_whole_page_and_escape_leads_back() {
        let (mut drawn, _) = window("done");
        assert_eq!(wide(&drawn), None);
        host::click(&mut drawn, "duel-whole");
        frames(&mut drawn);
        assert!(wide(&drawn).unwrap() > SIZE.0 - 100.0, "{:?}", wide(&drawn));
        press(&mut drawn, Key::Escape);
        assert_eq!(wide(&drawn), None);

        // Somebody who is on Home stays there.
        drawn.update(|s, tx| s.go(Place::Home, tx));
        frames(&mut drawn);
        drawn.update(|s, tx| ::duel::open(s, "duel_lamp", tx));
        frames(&mut drawn);
        assert!(wide(&drawn).is_some() && drawn.find("duel-whole").is_none());
        press(&mut drawn, Key::Escape);
        assert!(wide(&drawn).is_none() && drawn.state.page == Page::Start);
    }

    /// The tab behind the page has the same duel. The keyboard and what each has room for belong to the one in sight.
    #[test]
    fn a_duel_on_the_whole_page_is_not_drawn_a_second_time_behind_it() {
        let (mut drawn, _) = window("done");
        let leads = |drawn: &Runtime<App>| drawn.find("duel-to-A").is_some();
        assert!(leads(&drawn), "not all fit into the tab");
        host::click(&mut drawn, "duel-whole");
        frames(&mut drawn);
        assert!(!leads(&drawn));
        drawn.update(|_, tx| tx.focus("duel-tie", true));
        frames(&mut drawn);
        press(&mut drawn, Key::Enter);
        frames(&mut drawn);
        assert_eq!(on(&drawn), "duel-back");
        press(&mut drawn, Key::Enter);
        frames(&mut drawn);
        assert!(wide(&drawn).is_some(), "it only takes the question back");
        press(&mut drawn, Key::Escape);
        frames(&mut drawn);
        assert!(wide(&drawn).is_none() && leads(&drawn));
    }

    /// There is nothing to compare yet, and it would cover everything for as long as they work.
    #[test]
    fn while_the_attempts_work_a_duel_stands_beside_the_chat() {
        let (mut drawn, _) = window("working");
        assert!(drawn.find("duel-whole").is_none());
        // Several can stand there, each for another task.
        let said = host::words(&mut drawn);
        assert!(said.contains("Duel: Paint the lamp"), "{said}");
        drawn.update(|s, tx| ::duel::open(s, "duel_lamp", tx));
        frames(&mut drawn);
        assert_eq!(wide(&drawn), None);
    }

    /// It would lie over the duel that it is about.
    #[test]
    fn no_note_tells_of_a_duel_that_is_on_screen() {
        use delivery::notices::{Kind, Notice, Opens};
        for (sees, notes) in [(true, 0), (false, 1)] {
            let (mut drawn, _) = window("done");
            let event = types::tracker::Event {
                project: "project_work".into(),
                task: Some("task_lamp".into()),
                who: Author::User,
                what: types::tracker::Happened::Asked,
                text: "3 of 3 attempts have a result".into(),
                why: None,
                asks: None,
                leads_to: None,
                at: 1,
            };
            let event = sample("event_through", Author::User, 1, Content::Event(event));
            drawn.update(move |s, tx| {
                s.store.records.apply(Update::Record(Box::new(event)));
                if !sees {
                    s.go(Place::Home, tx);
                }
            });
            frames(&mut drawn);
            let notice = Notice {
                key: "event event_through".into(),
                kind: Kind::Question,
                title: "Waits for you".into(),
                text: "3 of 3 attempts have a result".into(),
                text_when_locked: String::new(),
                opens: Opens::Usage,
                session: None,
                home: None,
                choices: Vec::new(),
            };
            let told = delivery::windows::Told::Note(notice);
            drawn.update(move |s, tx| crate::parts::projects::delivery::says(s, Some(told), tx));
            frames(&mut drawn);
            let shown = usize::from(drawn.find("close-note-event event_through").is_some());
            assert_eq!(shown, notes, "{sees}");
        }
    }

    /// Nothing is sent, and what they write next still belongs to the answer.
    #[test]
    fn enter_in_an_answer_that_cannot_be_sent_leaves_the_keyboard_and_the_words_there() {
        for (words, is_known) in [("", true), ("  ", true), ("blue ", false)] {
            let (mut drawn, asked) = window("needs_user");
            if !is_known {
                let strange = records("needs_user").into_iter().find(|record| record.id == "task_a").unwrap();
                let Content::Task(task) = strange.content else { panic!() };
                let content = Content::Task(Box::new(Task { session: Some("ses_nobody_knows".into()), ..*task }));
                let strange = Record { revision: strange.revision + 1, content, ..strange };
                drawn.update(move |s, _| s.store.records.apply(Update::Record(Box::new(strange))));
                frames(&mut drawn);
            }
            press(&mut drawn, Key::Text("Not finished".into()));
            host::click(&mut drawn, "duel-answer-task_a");
            frames(&mut drawn);
            if !words.is_empty() {
                press(&mut drawn, Key::Text(words.into()));
            }
            press(&mut drawn, Key::Enter);
            press(&mut drawn, Key::Text("red".into()));
            assert_eq!(drawn.state.text_box.state.draft(HERE).unwrap().edit.text, "Not finished", "{words:?}");
            let tree = drawn.accessibility_tree();
            let answer = format!("{words}red");
            assert!(tree.nodes.iter().any(|(_, node)| node.value() == Some(&*answer)), "{words:?}");
            press(&mut drawn, Key::Enter);
            let sent = asked.take(&drawn.state.agents).into_iter().filter(|asked| asked.starts_with("send"));
            let expected: &[&str] = if is_known { &["send ses_task_a"] } else { &[] };
            assert_eq!(sent.collect::<Vec<_>>(), expected, "{words:?}");
            assert_eq!(drawn.state.problem.is_some_and(|why| why.contains("wasn't sent")), !is_known, "{words:?}");
        }
    }
}
