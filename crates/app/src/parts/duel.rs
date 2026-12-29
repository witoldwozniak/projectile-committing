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
            let talks = self.store.conversations(home);
            let coordinator = talks.iter().find(|session| session.agent.as_deref() == Some("coordinator"));
            let Some(session) = coordinator.or(talks.first()).map(|session| session.id.clone()) else {
                // The project has none, and a dialog needs none.
                return self.show(item, Beside::Over, tx);
            };
            self.go(Place::Session(session), tx);
        }
        self.show(item, Beside::Tab, tx);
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
        drawn.poll = Some(crate::poll);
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
            let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
                "place": {"folder": "/work"}, "check": "", "state": state, "session": null, "position": 1.0}))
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
}
