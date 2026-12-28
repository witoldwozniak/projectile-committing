//! The agents, models and efforts the server offers in a directory, read in the background.

use std::thread::ScopedJoinHandle;
use std::time::Duration;

use opencode_kit::async_task::block_on_fast;
use opencode_kit::client::Server;
use opencode_kit::integration::location_query;
use opencode_kit::plain_error::plain_error;
use rune::{Latest, Waker};
use serde_json::Value;

/// The server announces each list that changed on its own. Waiting this long turns a burst into one read.
const SETTLE: Duration = Duration::from_millis(150);

/// The lists of one directory.
pub struct Reader {
    latest: Latest<Result<Answers, String>>,
}

impl Default for Reader {
    fn default() -> Reader {
        Reader { latest: Latest::default().debounce(SETTLE) }
    }
}

/// The server's four lists.
pub struct Answers {
    pub providers: Value,
    pub config: Value,
    pub models: Value,
    pub agents: Value,
}

impl Reader {
    pub fn set_waker(&self, waker: Waker) {
        self.latest.set_waker(waker);
    }

    pub fn request(&self, server: &Server, directory: &str) {
        self.latest.request((server.clone(), directory.to_owned()), |(server, directory)| {
            fetch(&server, &location_query(Some(&directory)))
        });
    }

    /// An answer that arrived since the last time.
    pub fn take(&self) -> Option<Result<Answers, String>> {
        self.latest.take()
    }
}

fn fetch(server: &Server, query: &str) -> Result<Answers, String> {
    let get = |what: &str| {
        let text = block_on_fast(server.get_text_ready(&format!("/api/{what}{query}"))).map_err(|e| e.to_string());
        text.and_then(|text| rows(&text)).map_err(|e| format!("The {what} list didn't load: {}", plain_error(&e)))
    };
    std::thread::scope(|threads| {
        let [providers, config, models, agents] =
            ["provider", "config", "model", "agent"].map(|what| threads.spawn(move || get(what)));
        let list = |thread: ScopedJoinHandle<'_, Result<Value, String>>| thread.join().expect("a fetch panicked");
        Ok(Answers { providers: list(providers)?, config: list(config)?, models: list(models)?, agents: list(agents)? })
    })
}

/// The rows of a list. The server sends most lists as `{ "location": …, "data": […] }` and the config as a bare `[…]`.
/// Anything else is an error: the pickers would take it for an empty list.
fn rows(text: &str) -> Result<Value, String> {
    let mut answer: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let rows = if answer.is_object() { answer["data"].take() } else { answer };
    if rows.is_array() { Ok(rows) } else { Err("the server's answer isn't a list".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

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
