//! Carries what the window asks to its plugins in OpenCode, and the answers back, without looking inside either: that of
//! the display (`team/config/canvas`), and that of tools and project setups (`team/config/setups`).

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use opencode_kit::async_task::{AsyncQueue, async_queue, sleep_async};
use opencode_kit::client::Server;
use opencode_kit::integration::location_query;
use opencode_kit::wire_error::{WireError, WireKind};
use rune::Waker;
use rune_core::time::Instant;
use serde_json::{Value, json};
use types::Ticket;
use types::agents::DisplayRefusal;

use crate::guard;
use crate::reasons::{note, of_server, plain};

/// The name of the plugin's calls. OpenCode keeps what each session shows under the plugin's id, which is the same, so
/// it has the program's old name: with another one, every canvas would be empty.
pub const RPC: &str = "command-center.canvas";
/// The same of the plugin for tools and project setups.
pub const SETUPS: &str = "projectile-committing.setups";
/// The same of the plugin for tasks, which denies what nobody answers, and its event.
pub const TASKS: &str = "projectile-committing.tasks";
pub const OVERDUE: &str = "rpc.projectile-committing.tasks.requests";
/// The event that brings what changed.
pub const CHANGED: &str = "rpc.command-center.canvas.changed";
/// How long a plugin may still come once the server has loaded the folder: it installs some only after that. And how often
/// it's asked meanwhile.
const LATE: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_millis(200);

/// Asks again for a plugin that isn't there yet.
#[derive(Default)]
pub struct Patience {
    began: Option<Instant>,
    loaded: Option<Instant>,
}

impl Patience {
    /// Waits a moment. `false`: the server has loaded `directory`, and the plugin isn't there.
    pub async fn wait(&mut self, server: &Server, directory: &str) -> bool {
        let began = *self.began.get_or_insert_with(Instant::now);
        // When the server doesn't say, the plugin gets as long as any other that is late.
        let loads = self.loaded.is_none()
            && began.elapsed() < guard::STARTING
            && guard::is_loading(server, directory).await.unwrap_or(false);
        if !loads && self.loaded.get_or_insert_with(Instant::now).elapsed() >= LATE {
            return false;
        }
        sleep_async(AGAIN).await;
        true
    }
}

pub struct Question {
    pub ticket: Ticket,
    /// Comes back with the answer: the session of a canvas, or the folder of a setup.
    pub about: String,
    pub directory: String,
    pub method: String,
    pub input: Value,
}

pub struct Answer {
    pub ticket: Ticket,
    pub about: String,
    pub answer: Result<Value, DisplayRefusal>,
}

/// Asks the plugin `rpc` one question after the other in each folder, so changes are made in the order the person made them,
/// and a folder that takes long to load holds up no other.
pub fn connect(rpc: &'static str, server: Server, waker: Waker) -> (AsyncQueue<Question>, Receiver<Answer>) {
    let (answers, inbox) = channel();
    let mut lanes: HashMap<String, AsyncQueue<Question>> = HashMap::new();
    let questions = async_queue(rpc, move |question: Question| {
        let lane = lanes.entry(question.directory.clone());
        let lane = lane.or_insert_with(|| lane_of(rpc, server.clone(), answers.clone(), waker.clone()));
        // It ends when nobody listens any more.
        let is_open = lane.send(question).is_ok();
        std::future::ready(if is_open { ControlFlow::Continue(()) } else { ControlFlow::Break(()) })
    });
    (questions, inbox)
}

/// The questions of one folder.
fn lane_of(rpc: &'static str, server: Server, answers: Sender<Answer>, waker: Waker) -> AsyncQueue<Question> {
    async_queue(rpc, move |question: Question| {
        let (server, answers, waker) = (server.clone(), answers.clone(), waker.clone());
        async move {
            let answer = put(rpc, &server, &question).await.map_err(|error| refusal(&error, &question.directory));
            // Nobody listens any more once the window is closed.
            if answers.send(Answer { ticket: question.ticket, about: question.about, answer }).is_err() {
                return ControlFlow::Break(());
            }
            waker();
            ControlFlow::Continue(())
        }
    })
}

async fn put(rpc: &str, server: &Server, question: &Question) -> Result<Value, WireError> {
    let mut patience = Patience::default();
    loop {
        match ask(rpc, server, &question.directory, &question.method, &question.input).await {
            Err(error) if is_unavailable(&error) && patience.wait(server, &question.directory).await => {}
            answer => break answer,
        }
    }
}

/// What the plugin `rpc` answers in `directory` now, also while it still starts there.
pub async fn ask(rpc: &str, server: &Server, directory: &str, method: &str, input: &Value) -> Result<Value, WireError> {
    let path = format!("/api/rpc/{rpc}/{method}{}", location_query(Some(directory)));
    server.write("POST", &path, Some(json!({ "input": input }))).await.map(|mut answer| answer["output"].take())
}

/// Whether nobody in the folder knows the plugin. The question loads the folder's plugins when they weren't, and the
/// server answers this until they are there.
pub fn is_unavailable(error: &WireError) -> bool {
    let WireKind::Status { status: 400, message: Some(message), .. } = &error.kind else { return false };
    message.starts_with("RPC is unavailable")
}

pub(crate) fn refusal(error: &WireError, directory: &str) -> DisplayRefusal {
    match &error.kind {
        _ if guard::is_folder_gone(error) => {
            DisplayRefusal::Refused(format!("The folder {directory} isn't there any more."))
        }
        // An OpenCode too old for plugins like it answers 404.
        WireKind::Status { status: 404, .. } => DisplayRefusal::NoPlugin,
        _ if is_unavailable(error) => DisplayRefusal::NoPlugin,
        // The words of the plugin when it refused, without the transport's.
        WireKind::Status { status: 400, message: Some(message), .. } => {
            note(message);
            DisplayRefusal::Refused(of_server(message))
        }
        _ => DisplayRefusal::Failed(plain(error)),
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
            assert_eq!(refusal(&error, "/work"), DisplayRefusal::NoPlugin);
        }
        let no = "There is no file gone.md.";
        assert_eq!(refusal(&refused(400, no), "/work"), DisplayRefusal::Refused(no.into()));
        assert!(matches!(refusal(&refused(500, "broken"), "/work"), DisplayRefusal::Failed(_)));
    }

    #[test]
    fn a_folder_that_is_gone_is_no_server_without_the_plugin() {
        let mut error = refused(404, "Location not found: /work/gone");
        let WireKind::Status { tag, .. } = &mut error.kind else { unreachable!("it was made as one") };
        *tag = Some("LocationNotFoundError".into());
        let words = "The folder /work/gone isn't there any more.";
        assert_eq!(refusal(&error, "/work/gone"), DisplayRefusal::Refused(words.into()));
    }

    #[test]
    fn a_change_waits_until_the_server_has_loaded_the_plugins_of_the_folder() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server::new(&format!("http://{}", listener.local_addr().unwrap()));
        let answering = std::thread::spawn(move || {
            let loading = json!({"type": "rpc.unavailable", "message": format!("RPC is unavailable: {RPC}")});
            let done = json!({"output": {"revision": 1}});
            // In between it is asked whether it still loads the folder, for longer than a plugin may be late.
            let still = ("200 OK", json!({"data": []}));
            let loading = ("400 Bad Request", loading);
            let rounds = (LATE.as_millis() / AGAIN.as_millis()) as usize + 3;
            let waits = std::iter::repeat_n([loading, still], rounds).flatten();
            for (status, body) in waits.chain([("200 OK", done)]) {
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
        let (questions, inbox) = connect(RPC, server, std::sync::Arc::new(|| {}));
        let (session, directory) = ("ses_root".to_owned(), "/work".to_owned());
        let input = json!({"session": session, "file": "a.md"});
        questions
            .send(Question { ticket: Ticket(7), about: session, directory, method: "show".into(), input })
            .ok()
            .unwrap();
        let answer = inbox.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((answer.ticket, answer.answer), (Ticket(7), Ok(json!({"revision": 1}))));
        answering.join().unwrap();
    }

    #[test]
    fn a_folder_that_takes_long_to_load_holds_up_no_other() {
        let (server, _) = crate::calls::tests::played(|_, words| {
            let slow = words.contains("slow");
            Some(match words.starts_with("POST") {
                true if slow => (400, json!({"message": format!("RPC is unavailable: {RPC}")})),
                true => (200, json!({"output": 1})),
                false => (200, json!({"data": []})),
            })
        });
        let (questions, inbox) = connect(RPC, server, std::sync::Arc::new(|| {}));
        for (ticket, directory) in [(1, "/slow"), (2, "/fast"), (3, "/fast")] {
            let (about, directory, method) = (String::new(), directory.to_owned(), "show".to_owned());
            let question = Question { ticket: Ticket(ticket), about, directory, method, input: json!({}) };
            assert!(questions.send(question).is_ok());
        }
        let next = || inbox.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!([next(), next(), next()].map(|answer| answer.ticket), [Ticket(2), Ticket(3), Ticket(1)]);
    }
}
