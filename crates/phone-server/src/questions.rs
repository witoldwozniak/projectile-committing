//! The one question of the program that delivers (`crates/delivery`) which a phone sees and answers: whether agents that write
//! to each other a lot go on.
//!
//! That program asks more on the same socket, such as whether a new phone is the user's, and takes an answer to any of it from
//! whoever is connected. So nothing goes through here as it came. What is asked goes on only when it is that question, with
//! exactly its two answers. A phone answers by a number that is made here, for a question that is open now, and never names
//! what that program calls it.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use crate::delivery::SOCKET;
use crate::phones;

/// What the name of that question begins with, for two agents and for one that writes to many.
const ABOUT: [&str; 2] = ["talk between ses_", "talk from ses_"];
const TITLE: &str = "Agents write to each other a lot";
/// Its answers, in the order in which they stand there.
const ANSWERS: [&str; 2] = ["go_on", "stop"];
/// How often to look for that program while it isn't there.
const LOOK: Duration = Duration::from_secs(1);
/// Its sign of life, and how long it may say nothing. The sign comes every ten seconds.
const ALIVE: &str = "alive";
const SILENCE: Duration = Duration::from_secs(30);
/// How long it may take to hear an answer.
const PATIENCE: Duration = Duration::from_secs(1);

/// The question, as a phone gets it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Question {
    /// Its number, by which a phone answers it. Nobody can guess the one of a later question.
    pub id: String,
    pub title: &'static str,
    pub text: String,
    /// The conversation to look at.
    pub session: String,
    /// The folder of the project that it is about.
    #[serde(skip)]
    pub home: Option<String>,
}

struct Open {
    /// What the other program calls it. No phone gets to know this.
    key: String,
    question: Question,
}

#[derive(Default)]
struct State {
    open: Vec<Open>,
    /// Those that were open when the connection ended. One that is asked again word for word is the same.
    before: Vec<Open>,
    line: Option<UnixStream>,
}

#[derive(Default)]
pub struct Questions(Mutex<State>);

/// Why an answer didn't get through.
#[derive(Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// It isn't one of the two.
    Unknown,
    /// It was answered already, or never asked.
    Closed,
    /// The other program doesn't run.
    Away,
}

/// The question in `note`, when it is the one that phones get: what the other program calls it, its text, the conversation and
/// the folder of the project.
fn read(note: &Value) -> Option<(String, String, String, Option<String>)> {
    let key = note["key"].as_str().filter(|key| ABOUT.iter().any(|about| key.starts_with(about)))?;
    let answers = note["choices"].as_array()?.iter().map(|choice| choice["id"].as_str());
    if note["kind"] != "question" || !answers.eq(ANSWERS.map(Some)) {
        return None;
    }
    let home = note["home"].as_str().map(str::to_owned);
    Some((key.to_owned(), note["text"].as_str()?.to_owned(), note["opens"]["session"].as_str()?.to_owned(), home))
}

impl State {
    fn hear(&mut self, line: &str) {
        // What a newer program says is skipped, as everything is that isn't for phones.
        let Ok(told) = serde_json::from_str::<Value>(line) else { return };
        if told == ALIVE {
            // By now it has asked again what is still open.
            self.before.clear();
        }
        if let Some((key, text, session, home)) = read(&told["note"]) {
            self.open.retain(|open| open.key != key);
            let same = self.before.iter().position(|open| open.key == key && open.question.text == text);
            let id = same.map_or_else(phones::new_id, |at| self.before.remove(at).question.id);
            self.open.push(Open { key, question: Question { id, title: TITLE, text, session, home } });
        } else if let Some(key) = told["note_gone"].as_str() {
            self.open.retain(|open| open.key != key);
        }
    }

    /// Until the other program is back, nobody would hear an answer.
    fn left(&mut self) {
        self.before = std::mem::take(&mut self.open);
        self.line = None;
    }
}

impl Questions {
    /// Listens to the other program on the data in `folder`, again and again.
    pub fn start(folder: PathBuf) -> Arc<Questions> {
        let questions = Arc::new(Questions::default());
        let ours = questions.clone();
        std::thread::spawn(move || {
            loop {
                ours.listen(&folder);
                std::thread::sleep(LOOK);
            }
        });
        questions
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("nobody panics while holding it")
    }

    /// Until the connection ends.
    fn listen(&self, folder: &Path) {
        let Ok(stream) = UnixStream::connect(folder.join(SOCKET)) else { return };
        let ready = stream.set_read_timeout(Some(SILENCE)).and_then(|()| stream.set_write_timeout(Some(PATIENCE)));
        let Ok(write) = ready.and_then(|()| stream.try_clone()) else { return };
        self.state().line = Some(write);
        for line in BufReader::new(&stream).lines() {
            let Ok(line) = line else { break };
            self.state().hear(&line);
        }
        self.state().left();
        // One that hangs may still hold the other end.
        stream.shutdown(std::net::Shutdown::Both).ok();
    }

    /// Those that wait for the user.
    pub fn open(&self) -> Vec<Question> {
        self.state().open.iter().map(|open| open.question.clone()).collect()
    }

    /// The user's answer to the question with the number `id`. The first one counts.
    pub fn answer(&self, id: &str, answer: &str) -> Result<(), Unanswered> {
        let answer = ANSWERS.into_iter().find(|known| *known == answer).ok_or(Unanswered::Unknown)?;
        let mut state = self.state();
        let at = state.open.iter().position(|open| open.question.id == id).ok_or(Unanswered::Closed)?;
        let said = json!({ "chose": { "key": state.open[at].key, "choice": answer } });
        let line = state.line.as_mut().ok_or(Unanswered::Away)?;
        if line.write_all(format!("{said}\n").as_bytes()).is_err() {
            // The reader hears of the end and connects again. Then it is asked again, when it was not heard.
            line.shutdown(std::net::Shutdown::Both).ok();
            return Err(Unanswered::Away);
        }
        state.open.remove(at);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::time::Instant;

    use super::*;
    use crate::phones::tests::Folder;

    fn note(key: &str) -> Value {
        json!({ "note": {
            "key": key,
            "kind": "question",
            "title": TITLE,
            "text": "They set each other to work 20 times.",
            "opens": { "session": "ses_a" },
            "home": "/work/lamp",
            "choices": [{ "id": "go_on", "label": "Let them continue" }, { "id": "stop", "label": "Stop them" }],
        } })
    }

    fn hears(told: &[Value]) -> Vec<Question> {
        let mut state = State::default();
        told.iter().for_each(|told| state.hear(&told.to_string()));
        state.open.into_iter().map(|open| open.question).collect()
    }

    fn until(what: &str, is: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !is() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The example of the format has that question among everything else that the other program says.
    #[test]
    fn of_all_that_is_said_only_that_question_goes_on() {
        let all: Vec<Value> = serde_json::from_str(include_str!("../../delivery/format/told.json")).unwrap();
        let open = hears(&all);
        let [question] = &open[..] else { panic!("{open:?}") };
        assert_eq!(question.session, "ses_harbor");
        assert!(question.text.contains("set each other to work 20 times"), "{}", question.text);
        let sent = serde_json::to_string(question).unwrap();
        assert!(!sent.contains("talk between"), "{sent}");
        assert_eq!(hears(&[note("talk from ses_a")]).len(), 1);
    }

    #[test]
    fn whether_a_new_phone_is_the_users_is_never_asked_on_a_phone() {
        let with = |part: &str, value: Value| {
            let mut told = note("talk between ses_a ses_b");
            told["note"][part] = value;
            told
        };
        let choices = |ids: &[&str]| -> Value { ids.iter().map(|id| json!({ "id": id, "label": "Yes" })).collect() };
        for (what, told) in [
            ("its name", note("phone 0123abcd")),
            ("a name that only holds the other", note("phone talk between ses_a ses_b")),
            ("a name that nobody knows", note("talk about ses_a")),
            ("its answers", with("choices", choices(&["remove", "keep"]))),
            ("one answer more", with("choices", choices(&["go_on", "stop", "keep"]))),
            ("one answer less", with("choices", choices(&["go_on"]))),
            ("another order", with("choices", choices(&["stop", "go_on"]))),
            ("no answers", with("choices", Value::Null)),
            ("another kind", with("kind", "message".into())),
            ("no conversation", with("opens", "home".into())),
        ] {
            assert_eq!(hears(&[told]), [], "{what}");
        }
    }

    #[test]
    fn a_question_that_was_answered_elsewhere_goes() {
        let gone = |key: &str| json!({ "note_gone": key });
        let (one, two) = ("talk between ses_a ses_b", "talk from ses_c");
        assert_eq!(hears(&[note(one), note(two), gone(one)]).len(), 1);
        assert_eq!(hears(&[note(one), gone("talk")]).len(), 1);
        // The same agents, asked about again later, are another question.
        let mut state = State::default();
        state.hear(&note(one).to_string());
        let first = state.open[0].question.id.clone();
        state.hear(&gone(one).to_string());
        state.hear(&note(one).to_string());
        assert_ne!(state.open[0].question.id, first);
    }

    #[test]
    fn an_answer_gets_through_once_and_names_nothing_else() {
        let folder = Folder::new();
        let listener = UnixListener::bind(folder.0.join(SOCKET)).unwrap();
        let questions = Questions::start(folder.0.clone());
        let (mut there, _) = listener.accept().unwrap();
        let key = "talk between ses_a ses_b";
        let asks = format!("{}\n{}\n{}\n", json!({ "rests": false }), note("phone 0123abcd"), note(key));
        there.write_all(asks.as_bytes()).unwrap();
        until("the question", || !questions.open().is_empty());
        let open = questions.open();
        assert_eq!(open.len(), 1);
        let id = &*open[0].id;
        for (id, answer, why) in [
            (id, "keep", Unanswered::Unknown),
            (id, "remove", Unanswered::Unknown),
            (id, "", Unanswered::Unknown),
            (key, "stop", Unanswered::Closed),
            ("phone 0123abcd", "stop", Unanswered::Closed),
            ("0123abcd", "go_on", Unanswered::Closed),
            ("", "go_on", Unanswered::Closed),
        ] {
            assert_eq!(questions.answer(id, answer), Err(why), "{id} {answer}");
        }
        assert_eq!(questions.answer(id, "stop"), Ok(()));
        assert_eq!(questions.answer(id, "go_on"), Err(Unanswered::Closed), "the first one counts");
        // Nothing of what was refused was said.
        let mut said = String::new();
        BufReader::new(there.try_clone().unwrap()).read_line(&mut said).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&said).unwrap(), json!({ "chose": { "key": key, "choice": "stop" } }));
        there.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        assert!(BufReader::new(&there).read_line(&mut said).is_err(), "{said}");
    }

    #[test]
    fn while_the_other_program_is_away_nothing_is_asked_and_the_same_question_keeps_its_number() {
        let folder = Folder::new();
        let listener = UnixListener::bind(folder.0.join(SOCKET)).unwrap();
        let questions = Questions::start(folder.0.clone());
        let asks = || {
            let (mut there, _) = listener.accept().unwrap();
            there.write_all(format!("{}\n", note("talk from ses_a")).as_bytes()).unwrap();
            until("the question", || !questions.open().is_empty());
            (there, questions.open().remove(0).id)
        };
        let (there, id) = asks();
        drop(there);
        until("nothing", || questions.open().is_empty());
        assert_eq!(questions.answer(&id, "go_on"), Err(Unanswered::Closed));
        let (there, again) = asks();
        assert_eq!(again, id);
        // Once it has said all that is open, the same words are a new question.
        drop(there);
        until("nothing", || questions.open().is_empty());
        let (mut there, _) = listener.accept().unwrap();
        there.write_all(format!("\"{ALIVE}\"\n{}\n", note("talk from ses_a")).as_bytes()).unwrap();
        until("the question", || !questions.open().is_empty());
        assert_ne!(questions.open()[0].id, id);
    }
}
