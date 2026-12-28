//! Sends [`Command::Tell`] to OpenCode, until the adapter does it. Then this file goes, and `main.rs` takes the adapter as
//! it is. All other commands go through to the adapter.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use serde_json::json;
use types::{Agents, Command, Refusal, Ticket, Update, Waker};

use crate::http::{self, Broken, Call};

/// The tickets of the adapter count up from 1.
const OURS: u64 = 1 << 62;
const SILENCE: Duration = Duration::from_secs(20);

struct Letter {
    ticket: Ticket,
    session: String,
    body: String,
}

pub struct Telling<A> {
    adapter: A,
    url: String,
    password: String,
    sent: u64,
    letters: Option<Sender<Letter>>,
    answers: Option<Receiver<Update>>,
}

impl<A: Agents> Telling<A> {
    pub fn new(adapter: A, url: String, password: String) -> Telling<A> {
        Telling { adapter, url, password, sent: 0, letters: None, answers: None }
    }
}

impl<A: Agents> Agents for Telling<A> {
    fn connect(&mut self, waker: Waker) {
        let (letters, to_send) = channel::<Letter>();
        let (answer, answers) = channel();
        (self.letters, self.answers) = (Some(letters), Some(answers));
        let (url, sign_in) = (self.url.clone(), basic(&self.password));
        let wake = waker.clone();
        thread::spawn(move || {
            for letter in to_send {
                let (url, sign_in, answer, wake) = (url.clone(), sign_in.clone(), answer.clone(), wake.clone());
                // One that hangs doesn't hold up the others.
                thread::spawn(move || {
                    let ticket = letter.ticket;
                    let update = match post(&url, &sign_in, &letter) {
                        Ok(()) => Update::Done(ticket),
                        Err(why) => Update::Refused { ticket, why },
                    };
                    // At the end nobody listens any more.
                    if answer.send(update).is_ok() {
                        wake();
                    }
                });
            }
        });
        self.adapter.connect(waker);
    }

    fn send(&mut self, command: Command) -> Ticket {
        let Command::Tell { session, id, text, label, wake } = command else { return self.adapter.send(command) };
        self.sent += 1;
        let ticket = Ticket(OURS + self.sent);
        let body = json!({ "id": id, "text": text, "description": label, "resume": wake }).to_string();
        let letters = self.letters.as_ref().expect("connected before anything is sent");
        letters.send(Letter { ticket, session, body }).expect("the thread that sends runs as long as this");
        ticket
    }

    fn poll(&mut self) -> Vec<Update> {
        let mut updates = self.adapter.poll();
        updates.extend(self.answers.iter().flat_map(Receiver::try_iter));
        updates
    }

    fn session_id(&self) -> String {
        self.adapter.session_id()
    }

    fn message_id(&self) -> String {
        self.adapter.message_id()
    }
}

fn post(url: &str, sign_in: &str, letter: &Letter) -> Result<(), Refusal> {
    let path = format!("/api/session/{}/synthetic", letter.session);
    let body = Some(&*letter.body);
    let answer =
        http::send(&Call { method: "POST", base: url, path: &path, sign_in, proof: None, body, silence: SILENCE });
    let answer = answer.map_err(|broken| match broken {
        Broken::Unreached(why) | Broken::Stranger(why) | Broken::Lost(why) => Refusal::Unsure(why),
    })?;
    match answer.status {
        200 => Ok(()),
        status @ (400..500) => Err(Refusal::Failed(format!("OpenCode answered {status}: {}", words(answer)))),
        status => Err(Refusal::Unsure(format!("OpenCode answered {status}: {}", words(answer)))),
    }
}

fn words(answer: http::Answer) -> String {
    answer.text().unwrap_or_else(|broken| broken.words().to_owned())
}

fn basic(password: &str) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::from("Basic ");
    for three in format!("opencode:{password}").as_bytes().chunks(3) {
        let all = three.iter().fold(0_u32, |all, byte| all << 8 | u32::from(*byte)) << (8 * (3 - three.len()));
        for at in 0..4 {
            let digit = all >> (18 - 6 * at) & 63;
            text.push(if at <= three.len() { char::from(DIGITS[digit as usize]) } else { '=' });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_is_base64() {
        // From `printf 'opencode:test' | base64`, and with one and two letters more.
        assert_eq!(basic("test"), "Basic b3BlbmNvZGU6dGVzdA==");
        assert_eq!(basic("test1"), "Basic b3BlbmNvZGU6dGVzdDE=");
        assert_eq!(basic("test12"), "Basic b3BlbmNvZGU6dGVzdDEy");
    }
}
