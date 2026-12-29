//! What the user says after a pause can belong to their last message, and turn it around: "Do not delete the branch." —
//! "Only the old recordings in it." So it goes to the agent only once it is known what became of that message: it becomes a
//! part of it while it waits, and follows it once the agent has read it. If the message came back, or nobody knows, both
//! halves stand in the text box and the user decides.

use std::collections::BTreeMap;

use rune::Tx;
use types::agents::{Command, Refusal, Ticket};
use types::{Message, Update};
use voice_wire::GOES_ON;

use crate::{VoiceHost, keep, save, send_message, tell_agent};

/// So many seconds after somebody went on it has to be known what became of their message.
const SETTLES: f64 = 5.0;

/// The last message by voice of each thread.
pub type Messages = BTreeMap<String, Sent>;

#[derive(Debug, Default)]
pub struct Sent {
    message: String,
    /// Its text before the last change and after it, because the list of what waits can still have the old one.
    changed: Option<(String, String)>,
    asked: Option<Asked>,
    /// What they said since, and when that began.
    more: Vec<String>,
    since: f64,
    /// It isn't with the agent, or nobody knows. So nothing goes on with it by itself.
    back: bool,
    /// The harness said that it doesn't wait any more, whatever the list says.
    gone: bool,
}

/// The message is being changed.
#[derive(Debug)]
struct Asked {
    ticket: Ticket,
    before: String,
    whole: String,
    added: String,
}

impl Sent {
    pub fn new(message: String) -> Sent {
        Sent { message, ..Sent::default() }
    }

    /// Whether something that they said is still on its way.
    pub fn is_open(&self) -> bool {
        self.asked.is_some() || !self.more.is_empty()
    }

    #[cfg(test)]
    pub fn ticket(&self) -> Option<Ticket> {
        self.asked.as_ref().map(|asked| asked.ticket)
    }

    /// All of that.
    pub fn words(&self) -> Option<String> {
        let added = self.asked.iter().map(|asked| asked.added.as_str());
        let all: Vec<&str> = added.chain(self.more.iter().map(String::as_str)).collect();
        (!all.is_empty()).then(|| all.join(" "))
    }
}

/// They go on with their last message in `session`.
pub fn go_on<H: VoiceHost>(s: &mut H, session: &str, text: String, tx: &mut Tx) {
    let now = s.clock();
    let Some(sent) = s.voice_mut().messages.get_mut(session) else { return keep(s, session, text, tx) };
    if !sent.is_open() {
        sent.since = now;
    }
    sent.more.push(text);
    save(s);
    settle(s, session, tx);
}

/// Before each frame, because what became of a message shows only later.
pub fn poll<H: VoiceHost>(s: &mut H, tx: &mut Tx) {
    let open: Vec<String> =
        s.voice().messages.iter().filter(|(_, sent)| sent.is_open()).map(|(session, _)| session.clone()).collect();
    for session in open {
        settle(s, &session, tx);
    }
}

/// Sends on what they said since, if it is known by now where it belongs.
fn settle<H: VoiceHost>(s: &mut H, session: &str, tx: &mut Tx) {
    let Some(sent) = s.voice().messages.get(session).filter(|sent| sent.asked.is_none() && sent.is_open()) else {
        return;
    };
    let talk = s.store().talk(session);
    let was_read = talk.is_some_and(|talk| {
        talk.messages.iter().any(|message| matches!(message, Message::User(user) if user.id == sent.message))
    });
    let waits = talk.and_then(|talk| {
        talk.waiting.iter().map(|waiting| &waiting.message).find(|message| message.id == sent.message && !sent.gone)
    });
    if sent.back || s.store().is_gone(session) || (!was_read && waits.is_none() && s.clock() - sent.since > SETTLES) {
        return give_back(s, session, tx);
    }
    let added = sent.words().expect("it is open");
    if was_read {
        tell_agent(s, session, GOES_ON, "Goes on with the message before");
        send_message(s, session, added);
        return save(s);
    }
    let Some(waits) = waits else { return };
    let before = waits.text.clone();
    // The user can have changed it in the queue as well.
    let now = sent.changed.as_ref().filter(|(old, _)| *old == before).map_or(&before, |(_, new)| new);
    // Hex writes dots where a sentence stops in the middle.
    let whole = format!("{} {added}", now.trim_end().trim_end_matches("...").trim_end_matches('…'));
    let (session, message, text) = (session.to_owned(), sent.message.clone(), whole.clone());
    let ticket = s.send(Command::Rewrite { session: session.clone(), message, text });
    let sent = s.voice_mut().messages.get_mut(&session).expect("it was there");
    sent.more.clear();
    sent.asked = Some(Asked { ticket, before, whole, added });
}

/// The user decides about it, in the text box.
fn give_back<H: VoiceHost>(s: &mut H, session: &str, tx: &mut Tx) {
    let Some(sent) = s.voice_mut().messages.get_mut(session) else { return };
    let words = sent.words();
    (sent.asked, sent.back) = (None, true);
    sent.more.clear();
    if let Some(words) = words {
        save(s);
        keep(s, session, words, tx);
    }
}

pub fn hear<H: VoiceHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    match update {
        Update::Done(ticket) => answered(s, *ticket, None, tx),
        Update::Refused { ticket, why } => answered(s, *ticket, Some(why), tx),
        Update::NotSent { session, message, text, .. } => {
            let Some(sent) = s.voice_mut().messages.get_mut(session).filter(|sent| sent.message == *message) else {
                return;
            };
            // The window puts it into the text box, mostly with what was being added.
            sent.asked.take_if(|asked| text.ends_with(&asked.added));
            give_back(s, session, tx);
        }
        _ => {}
    }
}

fn answered<H: VoiceHost>(s: &mut H, ticket: Ticket, refused: Option<&Refusal>, tx: &mut Tx) {
    let now = s.clock();
    let is_it = |sent: &Sent| sent.asked.as_ref().is_some_and(|asked| asked.ticket == ticket);
    let Some((session, sent)) = s.voice_mut().messages.iter_mut().find(|(_, sent)| is_it(sent)) else { return };
    let session = session.clone();
    match refused {
        None => {
            let asked = sent.asked.take().expect("it was asked");
            sent.changed = Some((asked.before, asked.whole));
        }
        Some(Refusal::Changed(_)) => {
            // Nothing was done, because it doesn't wait any more. Mostly the agent was quicker, and that shows soon.
            let asked = sent.asked.take().expect("it was asked");
            sent.more.insert(0, asked.added);
            (sent.gone, sent.since) = (true, now);
        }
        // It can have been changed all the same.
        Some(_) => return give_back(s, &session, tx),
    }
    save(s);
    settle(s, &session, tx);
}
