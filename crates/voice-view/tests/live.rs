//! What the user says after a pause, with a real OpenCode server and the stand-in model. It depends on the order in which
//! the server's answers come. It needs `bun` and `bun install` in `team/`:
//! `cargo test -p voice-view --features live --test live`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use opencode::testing::live::Live;
use serde_json::{Value, json};
use types::agents::Ticket;
use types::{Message, Update};
use voice_view::testing::Talk;

const FIRST: &str = "Do not delete the branch.";
const SECOND: &str = "Only the old recordings in it.";
const THIRD: &str = "Thanks.";

struct Thread {
    live: Live,
    talk: Talk,
    session: String,
    told: usize,
    /// The window's tickets by those of the adapter.
    tickets: HashMap<Ticket, Ticket>,
}

impl Thread {
    /// A conversation with an agent that writes for `seconds`, which is over by the time it is talked with, or not.
    fn new(seconds: u64, over: bool) -> Thread {
        let work = json!({"text": "And so on. ".repeat(20), "pace": seconds * 1000 / 20});
        let rule = |said: &str, turn: Value| json!({"said": said, "turns": [turn], "again": true});
        let script = json!({"title": "A chat", "rules": [rule("Work", work), rule("", json!({"text": "All right."}))]});
        let mut live = Live::start(&script, "project", &[("notes.md", "# Notes\n")]);
        let session = live.say_first("Work");
        if over {
            live.until_quiet(&session);
        } else {
            let writes = |message: &Message| matches!(message, Message::Reply(reply) if !reply.text().is_empty());
            live.until("some text", |live| {
                live.store.talk(&session).is_some_and(|talk| talk.messages.iter().any(writes))
            });
        }
        let talk = Talk::new(&session, live.told.iter().map(|told| told.update.clone()));
        let told = live.told.len();
        Thread { live, talk, session, told, tickets: HashMap::new() }
    }

    /// One frame of the window. Returns whether something that was said waits.
    fn frame(&mut self) -> bool {
        for (ticket, command) in self.talk.commands() {
            self.tickets.insert(self.live.send(command), ticket);
        }
        self.live.listen();
        for told in &self.live.told[self.told..] {
            let mut update = told.update.clone();
            if let Update::Done(ticket) | Update::Refused { ticket, .. } = &mut update
                && let Some(known) = self.tickets.get(ticket)
            {
                *ticket = *known;
            }
            self.talk.hears(update);
        }
        self.told = self.live.told.len();
        std::thread::sleep(Duration::from_millis(10));
        self.talk.frame(0.01)
    }

    /// Says the second part so many seconds after the first, and the third right after that. Then waits until all of it is
    /// where it belongs.
    fn says_all(&mut self, pause: f32) {
        self.talk.says(FIRST, false);
        self.lasts(pause);
        self.talk.says(SECOND, true);
        self.frame();
        self.talk.says(THIRD, true);
        let begin = Instant::now();
        while self.frame() {
            assert!(begin.elapsed() < Duration::from_secs(30), "something still waits");
        }
        self.lasts(0.5);
        assert!(self.talk.text_box().is_empty(), "nothing went wrong: {:?}", self.talk.text_box());
    }

    fn lasts(&mut self, seconds: f32) {
        let begin = Instant::now();
        while begin.elapsed().as_secs_f32() < seconds {
            self.frame();
        }
    }

    /// What the user said, as the server has it, in order.
    fn said(&mut self) -> Vec<String> {
        let session = self.session.clone();
        self.live.until("that all was read", |live| {
            live.store.talk(&session).is_some_and(|talk| talk.waiting.is_empty()) && !live.store.works(&session)
        });
        let messages = self.live.ask("GET", &format!("/api/session/{session}/message?type=user"), &Value::Null);
        let mut all: Vec<(u64, String)> = messages["data"]
            .as_array()
            .expect("a list of messages")
            .iter()
            .map(|message| {
                let text = message["text"].as_str().expect("a text").to_owned();
                (message["time"]["created"].as_u64().expect("a time"), text)
            })
            .collect();
        all.sort();
        all.into_iter().map(|(_, text)| text).collect()
    }

    /// How often the chat says that a message goes on with the one before.
    fn marks(&self) -> usize {
        let talk = self.live.store.talk(&self.session).expect("it is open");
        let marks =
            |message: &&Message| matches!(message, Message::Notice(notice) if notice.text.contains("Goes on with"));
        talk.messages.iter().filter(marks).count()
    }
}

#[test]
fn what_follows_becomes_one_message_while_the_agent_works() {
    for pause in [0.0, 1.0] {
        let mut thread = Thread::new(8, false);
        thread.says_all(pause);
        assert_eq!(thread.said(), ["Work", &format!("{FIRST} {SECOND} {THIRD}")], "after {pause} s");
        assert_eq!(thread.marks(), 0);
    }
}

#[test]
fn what_follows_is_marked_once_the_agent_has_read_the_first_part() {
    for pause in [0.0, 1.0] {
        let mut thread = Thread::new(0, true);
        thread.says_all(pause);
        let said = thread.said();
        assert_eq!(
            (said[1].as_str(), said[1..].join(" ")),
            (FIRST, format!("{FIRST} {SECOND} {THIRD}")),
            "after {pause} s"
        );
        assert_eq!(thread.marks(), said.len() - 2, "{said:?}");
    }
}
