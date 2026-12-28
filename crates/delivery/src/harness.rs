//! The harness, also before it is there: this program starts first, because OpenCode is told at its start where the
//! tracker is.

use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use opencode::Opencode;
use types::{Agents, Command, Refusal, Ticket, Update, Waker};

use crate::tell::Telling;

/// How often it looks for the server.
const AGAIN: Duration = Duration::from_secs(1);

enum News {
    /// The server's address, once it answers.
    Found(Box<dyn FnOnce() -> Telling<Opencode> + Send>),
    Nobody(String),
}

/// OpenCode, as soon as its server answers.
#[derive(Default)]
pub struct Harness {
    found: Option<Telling<Opencode>>,
    looks: Option<(Receiver<News>, Waker)>,
    /// Commands from before that.
    refused: Vec<Ticket>,
    tickets: u64,
}

impl Agents for Harness {
    fn connect(&mut self, waker: Waker) {
        let (tell, news) = channel();
        let wake = waker.clone();
        thread::spawn(move || {
            let mut said = String::new();
            loop {
                let found = match opencode::find_server() {
                    Ok(server) => {
                        let password = std::env::var("OPENCODE_SERVER_PASSWORD").unwrap_or_default();
                        let url = server.base.clone();
                        Some(News::Found(Box::new(move || Telling::new(Opencode::new(server), url, password))))
                    }
                    Err(why) if why != said => {
                        said.clone_from(&why);
                        Some(News::Nobody(why))
                    }
                    Err(_) => None,
                };
                let done = matches!(found, Some(News::Found(_)));
                if let Some(news) = found {
                    if tell.send(news).is_err() {
                        return;
                    }
                    wake();
                }
                if done {
                    return;
                }
                thread::sleep(AGAIN);
            }
        });
        self.looks = Some((news, waker));
    }

    fn send(&mut self, command: Command) -> Ticket {
        if let Some(found) = &mut self.found {
            return found.send(command);
        }
        self.tickets += 1;
        // The adapter counts from 1.
        let ticket = Ticket(u64::MAX - self.tickets);
        self.refused.push(ticket);
        ticket
    }

    fn poll(&mut self) -> Vec<Update> {
        let why = || Refusal::Unsure("OpenCode isn't there yet.".into());
        let refused = self.refused.drain(..).map(|ticket| Update::Refused { ticket, why: why() });
        let mut updates: Vec<Update> = refused.collect();
        if let Some((news, waker)) = &self.looks {
            for news in news.try_iter() {
                match news {
                    News::Found(make) => {
                        let mut found = make();
                        found.connect(waker.clone());
                        self.found = Some(found);
                    }
                    News::Nobody(why) => updates.push(Update::Offline(why)),
                }
            }
        }
        if let Some(found) = &mut self.found {
            updates.extend(found.poll());
        }
        updates
    }

    fn session_id(&self) -> String {
        self.found.as_ref().expect("nobody starts a session here").session_id()
    }

    fn message_id(&self) -> String {
        self.found.as_ref().expect("nobody writes a message here").message_id()
    }
}
