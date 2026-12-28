//! Carries what the window asks of our own plugins in OpenCode, and the answers back, without looking inside either: the
//! display's (`team/config/canvas`), and the one for tools and project setups, which isn't made yet.

use std::ops::ControlFlow;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use opencode_kit::async_task::{AsyncQueue, async_queue, sleep_async};
use opencode_kit::client::Server;
use opencode_kit::integration::location_query;
use opencode_kit::plain_error::plain_error;
use opencode_kit::wire_error::{WireError, WireKind};
use rune::Waker;
use rune_core::time::Instant;
use serde_json::{Value, json};
use types::Ticket;
use types::agents::{DisplayRefusal, Update};

/// The name of the plugin's calls. OpenCode keeps what each session shows under the plugin's id, which is the same, so
/// it has the program's old name: with another one, every canvas would be empty.
pub const RPC: &str = "command-center.canvas";
/// The event that brings what changed.
pub const CHANGED: &str = "rpc.command-center.canvas.changed";
/// The same for the plugin for tools and project setups. What it sends names the folder as `directory`, and the window
/// gets all of it.
pub const SETUPS_RPC: &str = "projectile-committing.setups";
pub const SETUPS_CHANGED: &str = "rpc.projectile-committing.setups.changed";
/// How long the server gets to load the plugins of a folder, and how often it's asked meanwhile.
const LOADING: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_millis(200);

/// Which plugin is asked.
#[derive(Clone)]
pub enum About {
    Display { session: String },
    Setups,
}

pub struct Question {
    pub ticket: Ticket,
    pub about: About,
    pub directory: String,
    pub method: String,
    pub input: Value,
}

impl Question {
    fn answered(self, answer: Result<Value, DisplayRefusal>) -> Update {
        let ticket = Some(self.ticket);
        match self.about {
            About::Display { session } => Update::Display { ticket, session, answer },
            About::Setups => Update::Setups { ticket, directory: self.directory, answer },
        }
    }
}

/// Asks the plugins one question after the other, so changes are made in the order the person made them.
pub fn connect(server: Server, waker: Waker) -> (AsyncQueue<Question>, Receiver<Update>) {
    let (answers, inbox) = channel();
    let questions = async_queue("display", move |question: Question| {
        let (server, answers, waker) = (server.clone(), answers.clone(), waker.clone());
        async move {
            let answer = put(&server, &question).await.map_err(|error| refusal(&error));
            // Nobody listens any more once the window is closed.
            if answers.send(question.answered(answer)).is_err() {
                return ControlFlow::Break(());
            }
            waker();
            ControlFlow::Continue(())
        }
    });
    (questions, inbox)
}

async fn put(server: &Server, question: &Question) -> Result<Value, WireError> {
    let plugin = match question.about {
        About::Display { .. } => RPC,
        About::Setups => SETUPS_RPC,
    };
    let path = format!("/api/rpc/{plugin}/{}{}", question.method, location_query(Some(&question.directory)));
    let started = Instant::now();
    let mut answer = loop {
        match server.write("POST", &path, Some(json!({ "input": question.input }))).await {
            Err(error) if is_unavailable(&error) && started.elapsed() < LOADING => sleep_async(AGAIN).await,
            answer => break answer?,
        }
    };
    Ok(answer["output"].take())
}

/// Whether nobody in the folder knows the plugin. The question loads the folder's plugins when they weren't, and the
/// server answers this until they are there.
fn is_unavailable(error: &WireError) -> bool {
    let WireKind::Status { status: 400, message: Some(message), .. } = &error.kind else { return false };
    message.starts_with("RPC is unavailable")
}

fn refusal(error: &WireError) -> DisplayRefusal {
    match &error.kind {
        // An OpenCode too old for plugins like it answers 404.
        WireKind::Status { status: 404, .. } => DisplayRefusal::NoPlugin,
        _ if is_unavailable(error) => DisplayRefusal::NoPlugin,
        // The words of the plugin when it refused, without the transport's.
        WireKind::Status { status: 400, message: Some(message), .. } => DisplayRefusal::Refused(message.clone()),
        _ => DisplayRefusal::Failed(plain_error(&error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(status: u16, message: &str) -> WireError {
        let mut error = WireError::from(String::new());
        error.kind = WireKind::Status { status, message: Some(message.into()), tag: None };
        error
    }

    #[test]
    fn a_server_without_the_plugin_is_told_from_a_plugin_that_refuses() {
        let unavailable = format!("RPC is unavailable: {RPC}");
        for error in [refused(404, "Not found"), refused(400, &unavailable)] {
            assert_eq!(refusal(&error), DisplayRefusal::NoPlugin);
        }
        let no = "There is no file gone.md.";
        assert_eq!(refusal(&refused(400, no)), DisplayRefusal::Refused(no.into()));
        assert!(matches!(refusal(&refused(500, "broken")), DisplayRefusal::Failed(_)));
    }

    #[test]
    fn a_change_waits_until_the_server_has_loaded_the_plugins_of_the_folder() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server::new(&format!("http://{}", listener.local_addr().unwrap()));
        let answering = std::thread::spawn(move || {
            let loading = json!({"type": "rpc.unavailable", "message": format!("RPC is unavailable: {RPC}")});
            let done = json!({"output": {"revision": 1}});
            for (status, body) in [("400 Bad Request", loading), ("200 OK", done)] {
                let mut request = BufReader::new(listener.accept().unwrap().0);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    request.read_line(&mut line).unwrap();
                    let line = line.trim().to_ascii_lowercase();
                    if let Some(value) = line.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                request.read_exact(&mut vec![0; length]).unwrap();
                let (body, socket) = (body.to_string(), request.get_mut());
                let head = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\nconnection: close\r\n");
                write!(socket, "{head}content-length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let (questions, inbox) = connect(server, std::sync::Arc::new(|| {}));
        let (session, directory) = ("ses_root".to_owned(), "/work".to_owned());
        let input = json!({"session": session, "file": "a.md"});
        let about = About::Display { session: session.clone() };
        questions.send(Question { ticket: Ticket(7), about, directory, method: "show".into(), input }).ok().unwrap();
        let answer = inbox.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(answer, Update::Display { ticket: Some(Ticket(7)), session, answer: Ok(json!({"revision": 1})) });
        answering.join().unwrap();
    }
}
