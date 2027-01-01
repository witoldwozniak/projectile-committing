//! The agents, models and efforts the server offers in a directory, read in the background.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use opencode_kit::async_task::{sleep_async, spawn_async_after};
use opencode_kit::client::Server;
use opencode_kit::integration::location_query;
use rune::Waker;
use serde_json::Value;

use crate::reasons::{note, plain_text};

/// The server announces each list that changed on its own. Waiting this long turns a burst into one read.
const SETTLE: Duration = Duration::from_millis(150);

/// How long the default model is left alone after it was read. A conversation that works moves it with every step.
const PAUSE: Duration = Duration::from_secs(1);

/// The lists of one directory. Only the answer to the last request counts.
#[derive(Default)]
pub struct Reader(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// The number of the last request.
    last: AtomicU64,
    slot: Mutex<Slot>,
    /// Whether the default model is being read, and whether it was asked for again since that began.
    default: Mutex<(bool, bool)>,
}

#[derive(Default)]
struct Slot {
    answer: Option<Result<Answers, String>>,
    default: Option<Result<Value, String>>,
    waker: Option<Waker>,
}

impl Shared {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().expect("nobody panics while holding it")
    }
}

/// The server's lists.
pub struct Answers {
    pub providers: Value,
    pub models: Value,
    /// The model that answers where neither a session nor its agent has one. `null` while the server has none.
    pub default_model: Value,
    pub agents: Value,
    /// Who can be signed in to, and who is.
    pub integrations: Value,
    pub commands: Value,
    pub skills: Value,
    /// The names of the commands that the project brings.
    pub own_commands: Vec<String>,
    pub directory: String,
}

/// Where a project keeps its commands.
const COMMANDS: [&str; 2] = [".opencode/command", ".opencode/commands"];

impl Reader {
    pub fn set_waker(&self, waker: Waker) {
        self.0.slot().waker = Some(waker);
    }

    pub fn request(&self, server: &Server, directory: &str) {
        let (shared, server, directory) = (self.0.clone(), server.clone(), directory.to_owned());
        let mine = shared.last.fetch_add(1, Ordering::SeqCst) + 1;
        let read = async move {
            let is_last = || shared.last.load(Ordering::SeqCst) == mine;
            if !is_last() {
                return;
            }
            let answer = fetch(&server, &directory).await;
            let mut slot = shared.slot();
            if is_last() {
                slot.answer = Some(answer);
                let waker = slot.waker.clone();
                drop(slot);
                waker.inspect(|wake| wake());
            }
        };
        spawn_async_after("catalog", SETTLE, read).expect("no timer thread");
    }

    /// An answer that arrived since the last time.
    pub fn take(&self) -> Option<Result<Answers, String>> {
        self.0.slot().answer.take()
    }

    /// Reads only [`Answers::default_model`] again, which changes far more often than the lists. One read runs at a time:
    /// whatever asks during it gets one more after it, however often that was.
    pub fn request_default(&self, server: &Server, directory: &str) {
        let reads = |shared: &Shared, ended: bool| {
            let mut state = shared.default.lock().expect("nobody panics while holding it");
            let (reading, again) = *state;
            *state = if ended { (again, false) } else { (true, reading) };
            if ended { again } else { !reading }
        };
        if !reads(&self.0, false) {
            return;
        }
        let (shared, server, directory) = (self.0.clone(), server.clone(), directory.to_owned());
        let read = async move {
            loop {
                let answer = default_model(&server, &directory).await;
                let waker = {
                    let mut slot = shared.slot();
                    slot.default = Some(answer);
                    slot.waker.clone()
                };
                waker.inspect(|wake| wake());
                sleep_async(PAUSE).await;
                if !reads(&shared, true) {
                    return;
                }
            }
        };
        spawn_async_after("default model", SETTLE, read).expect("no timer thread");
    }

    /// The default model, if it was read since the last time.
    pub fn take_default(&self) -> Option<Result<Value, String>> {
        self.0.slot().default.take()
    }
}

async fn fetch(server: &Server, directory: &str) -> Result<Answers, String> {
    let query = location_query(Some(directory));
    let get = async |what: &str| {
        let text = server.get_text_ready(&format!("/api/{what}{query}")).await.map_err(|e| e.to_string());
        let rows = text.and_then(|text| rows(&text));
        rows.map_err(|e| format!("The {what} list didn't load: {}", plain_text(&e)))
    };
    let mut own_commands = Vec::new();
    for folder in COMMANDS {
        // Most projects have none.
        let listed = server.get(&format!("/api/fs/list{query}&path={folder}")).await.unwrap_or_default();
        let paths = listed["data"].as_array().into_iter().flatten().filter_map(|row| row["path"].as_str());
        let names = paths.filter_map(|path| path.rsplit('/').next()?.strip_suffix(".md"));
        own_commands.extend(names.map(str::to_owned));
    }
    Ok(Answers {
        providers: get("provider").await?,
        models: get("model").await?,
        default_model: default_model(server, directory).await?,
        agents: get("agent").await?,
        integrations: get("integration").await?,
        commands: get("command").await?,
        skills: get("skill").await?,
        own_commands,
        directory: directory.to_owned(),
    })
}

/// This one is no list: the server leaves `data` out while it has no model.
async fn default_model(server: &Server, directory: &str) -> Result<Value, String> {
    let answer = server.get_ready(&format!("/api/model/default{}", location_query(Some(directory)))).await;
    let model = answer.map(|mut answer| answer["data"].take());
    model.map_err(|e| format!("The default model didn't load: {}", plain_text(&e.to_string())))
}

/// The rows of a list. The server sends most lists as `{ "location": …, "data": […] }`, and some as a bare `[…]`.
/// Anything else is an error: the pickers would take it for an empty list.
fn rows(text: &str) -> Result<Value, String> {
    let mut answer: Value = serde_json::from_str(text).map_err(|e| {
        note(&format!("a list can't be read: {e}"));
        "The answer can't be read. This window and the part of the app that runs the agents may be of different versions"
    })?;
    let rows = if answer.is_object() { answer["data"].take() } else { answer };
    if rows.is_array() { Ok(rows) } else { Err("the answer isn't a list".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_model_is_read_alone_and_once_at_a_time() {
        let (server, asked) = crate::calls::tests::played(|count, _| {
            Some((200, serde_json::json!({"data": {"id": format!("m{count}"), "providerID": "p"}})))
        });
        let reader = Reader::default();
        let read = |reader: &Reader| loop {
            match reader.take_default() {
                Some(answer) => return answer.unwrap()["id"].as_str().unwrap().to_owned(),
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        // However often it is asked for while one read runs, one more follows it.
        (0..20).for_each(|_| reader.request_default(&server, "/work"));
        assert_eq!(read(&reader), "m1");
        (0..20).for_each(|_| reader.request_default(&server, "/work"));
        assert_eq!(read(&reader), "m2");
        std::thread::sleep(PAUSE * 2);
        assert!(reader.take_default().is_none() && reader.take().is_none(), "nobody asked for a third");
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked, vec!["GET /api/model/default?location%5Bdirectory%5D=%2Fwork"; 2], "none of the lists");
        // After that it begins again.
        reader.request_default(&server, "/work");
        assert_eq!(read(&reader), "m3");
    }

    #[test]
    fn both_shapes_of_a_list_are_read() {
        assert_eq!(rows(r#"{"location":{},"data":[1]}"#), Ok(serde_json::json!([1])));
        assert_eq!(rows("[1]"), Ok(serde_json::json!([1])));
    }

    #[test]
    fn anything_else_is_an_error_and_not_an_empty_list() {
        for answer in ["{}", r#"{"data":null}"#, "null", "<html>"] {
            assert!(rows(answer).is_err(), "{answer}");
        }
    }
}
