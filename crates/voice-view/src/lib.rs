//! What the window shows of a conversation by voice: a bar in the place of the text box, and the settings of the voices.
//! It also follows the thread and hands the program `voice` what there is to say. That program listens and speaks, and
//! is described in `crates/voice/README.md`. This crate belongs to the "Voice" part of docs/plan.md.
//!
//! The window starts the program with [`voice_wire::Program`], gives what it tells to [`hear_voice`], and carries what
//! this part asks to it ([`VoiceHost::ask_voice`]). It also tells [`focus`] whenever the window gets or loses the focus.

use std::collections::BTreeMap;

use host::{Host, Insert};
use rune::{Key, KeyEvent, Tx};
use types::agents::{Command, Prompt, Start, Ticket, When};
use types::{Update, tracker};
use voice_wire::{Ask, Choices, Files, GOES_ON, Heard, LISTENED_TO, READ_AGAIN, Tell, Voice};

mod bar;
mod follow;
mod scenes;
mod settings;

pub use bar::{button, sign, view};
pub use follow::Followed;
pub use scenes::scenes;
pub use settings::settings;

/// The key that is held to talk, when the user chose that.
pub const HOLD: Key = Key::Function(9);

#[derive(Default)]
pub struct State {
    /// The thread that is switched to voice. Only one at a time, because there is one microphone.
    session: Option<String>,
    /// What the program was asked to listen for: the thread, with a number that is new each time. What was said before
    /// voice was switched off, or before another thread, comes with another one.
    listening: Option<String>,
    count: u64,
    /// The new conversations that were started with the user's first words, with what they said there next, until the
    /// harness knows them. There can be several, because the user can go from one to another.
    starting: BTreeMap<String, Vec<Said>>,
    /// The last message that was sent by voice, in case the user goes on with it.
    last: Option<Sent>,
    /// That message is being changed, because they went on with it.
    joining: Option<Joining>,
    /// Nobody knows whether the screen is locked, so it listens only once the user asks for it.
    unsure: bool,
    now: voice_wire::State,
    /// Whether the agent knows that it is listened to.
    agent_knows: bool,
    followed: Followed,
    setup: Option<Setup>,
    /// What the user said last, and what they heard of the answer that they talked over.
    said: String,
    heard: Option<Heard>,
    /// What they said in this thread and has to be looked at, because its beginning may be missing. The bar shows it.
    check: Option<(String, String)>,
    /// Whether what was left of it by an earlier window was taken over.
    restored: bool,
    /// The program has the microphone open.
    microphone: bool,
    held: bool,
    /// Whether the settings stand over the bar.
    open: bool,
    /// What is about to be downloaded, once its license was seen.
    agreeing: Option<String>,
    installing: Option<(String, u64, u64)>,
}

/// Something for the agent.
#[derive(Clone, Debug)]
struct Said {
    text: String,
    heard: Option<Heard>,
    /// It goes on with what was sent before.
    follows: bool,
}

#[derive(Clone, Debug)]
struct Sent {
    session: String,
    message: String,
}

struct Joining {
    ticket: Ticket,
    /// The message that is being changed.
    sent: Sent,
    /// What is added to it, and what they said since.
    added: String,
    more: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Setup {
    choices: Choices,
    listening: Files,
    voices: Vec<Voice>,
}

impl Setup {
    /// Whether it can listen, and answer in at least one language.
    fn is_ready(&self) -> bool {
        self.listening.installed && self.voices.iter().any(|voice| voice.chosen && voice.files.installed)
    }
}

impl State {
    /// The thread that is switched to voice.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// Whether the microphone is open, also in the moment until it closes.
    pub fn microphone_is_on(&self) -> bool {
        self.microphone
    }

    /// Whether the user has to ask for listening. Until the models are there it is of no use.
    fn is_unsure(&self) -> bool {
        self.unsure && self.now == voice_wire::State::Off
    }
}

/// The window, as this part sees it.
pub trait VoiceHost: Host {
    fn voice(&self) -> &State;
    fn voice_mut(&mut self) -> &mut State;
    /// Asks the program `voice`, and starts it first if it doesn't run. What goes wrong is told to the person.
    fn ask_voice(&mut self, ask: Ask);
}

/// Switches `session` to voice, or back.
pub fn switch<H: VoiceHost>(s: &mut H, session: &str, tx: &mut Tx) {
    let before = s.voice().session.clone();
    if let Some(before) = &before {
        stop(s, before, tx);
    }
    if before.as_deref() == Some(session) {
        return;
    }
    // What stands in the thread already isn't read out.
    let followed = Followed::from_now(s.store(), session);
    let voice = s.voice_mut();
    voice.session = Some(session.to_owned());
    voice.followed = followed;
    let ready = voice.setup.as_ref().is_none_or(Setup::is_ready);
    voice.open = !ready;
    if ready {
        listen(s, true);
    }
}

/// Listens for the thread that is switched to voice, from now on. `pressed`: because the user has just asked for it.
fn listen<H: VoiceHost>(s: &mut H, pressed: bool) {
    let voice = s.voice_mut();
    let session = voice.session.clone().expect("a thread is switched to voice");
    voice.count += 1;
    let to = format!("{} {session}", voice.count);
    voice.listening = Some(to.clone());
    voice.unsure = false;
    s.ask_voice(Ask::Listen { to, pressed });
}

/// The user asks for it after the microphone was closed: they had talked for very long, or nobody knew whether they are
/// there.
fn listen_again<H: VoiceHost>(s: &mut H) {
    if let Some(to) = s.voice().listening.clone() {
        s.voice_mut().unsure = false;
        s.ask_voice(Ask::Listen { to, pressed: true });
    }
}

fn stop<H: VoiceHost>(s: &mut H, session: &str, tx: &mut Tx) {
    s.ask_voice(Ask::Stop);
    put_away(s, tx);
    if std::mem::take(&mut s.voice_mut().agent_knows) {
        tell_agent(s, session, READ_AGAIN, "Voice is off");
    }
    let voice = s.voice_mut();
    voice.session = None;
    voice.listening = None;
    voice.heard = None;
    voice.said.clear();
    (voice.held, voice.open, voice.unsure) = (false, false, false);
}

/// Something that the user didn't type. The agent reads it with their next words.
fn tell_agent<H: VoiceHost>(s: &mut H, session: &str, text: &str, label: &str) {
    // A new conversation starts with the user's first words.
    if s.store().session(session).is_some() {
        let id = s.message_id();
        s.send(Command::Tell {
            session: session.to_owned(),
            id,
            text: text.to_owned(),
            label: Some(label.to_owned()),
            wake: false,
        });
    }
}

/// Takes in what the program `voice` tells.
pub fn hear_voice<H: VoiceHost>(s: &mut H, tell: Tell, tx: &mut Tx) {
    match tell {
        Tell::Setup { choices, listening, voices } => {
            let was_ready = s.voice().setup.as_ref().is_some_and(Setup::is_ready);
            let setup = Setup { choices, listening, voices };
            let ready = setup.is_ready();
            s.voice_mut().setup = Some(setup);
            if s.voice().session.is_some() && s.voice().now == voice_wire::State::Off {
                if ready && !was_ready {
                    s.voice_mut().open = false;
                    // They may have gone away while it was downloaded.
                    listen(s, false);
                } else if !ready {
                    s.voice_mut().open = true;
                }
            }
        }
        Tell::State { state } => {
            s.voice_mut().now = state;
        }
        Tell::Turn { to, text, heard, check, follows } => turn(s, &to, Said { text, heard, follows }, check, tx),
        Tell::Microphone { open } => s.voice_mut().microphone = open,
        Tell::Checked { send: true } => send_checked(s),
        Tell::Checked { send: false } => put_away(s, tx),
        Tell::Interrupted { heard } => s.voice_mut().heard = Some(heard),
        Tell::WentOn => s.voice_mut().heard = None,
        Tell::TooLong => {
            // The key has to be pressed again.
            s.voice_mut().held = false;
            s.say("You talked for as long as one message can be. It was sent, and the microphone is closed.".into());
        }
        Tell::Locked => {
            if let Some(session) = s.voice().session.clone() {
                stop(s, &session, tx);
                s.say("The screen was locked, so voice was switched off.".into());
            }
        }
        Tell::Unsure => s.voice_mut().unsure = s.voice().session.is_some(),
        Tell::Installing { what, done, total } => s.voice_mut().installing = Some((what, done, total)),
        Tell::InstallEnded { .. } => s.voice_mut().installing = None,
        Tell::Problem { text } => s.say(text),
    }
}

/// The user has said something: it goes to the agent like a message that was typed, also into its running work.
fn turn<H: VoiceHost>(s: &mut H, to: &str, said: Said, check: bool, tx: &mut Tx) {
    let (_, session) = to.split_once(' ').expect("the program gives back what it was given");
    if s.voice().listening.as_deref() != Some(to) {
        // Voice was switched off meanwhile, or the thread was left. The user decides whether it is still meant.
        return keep(s, session, said.text, tx);
    }
    let voice = s.voice_mut();
    voice.said.clone_from(&said.text);
    voice.heard.clone_from(&said.heard);
    // Whatever they say next, what they had to look at is not forgotten.
    put_away(s, tx);
    if check {
        // The answer was cut off all the same, and what they send later says nothing of it.
        if let Some(heard) = &said.heard {
            tell_agent(s, session, &heard.note(), "Talked over the answer");
        }
        return hold_back(s, Some((session.to_owned(), said.text)));
    }
    deliver(s, session, said);
}

/// Sends what was said to the agent.
fn deliver<H: VoiceHost>(s: &mut H, session: &str, said: Said) {
    if s.store().session(session).is_some() {
        send(s, session, said);
    } else if let Some(later) = s.voice_mut().starting.get_mut(session) {
        later.push(said);
    } else {
        start(s, session, said.text);
    }
}

/// The name under which the window keeps the words that wait, in case it is closed.
const KEPT: &str = "voice";

fn hold_back<H: VoiceHost>(s: &mut H, words: Option<(String, String)>) {
    s.keep(KEPT, serde_json::to_value(&words).expect("two texts can be written"));
    s.voice_mut().check = words;
}

/// The user has seen or heard the words that waited, and wants them sent.
fn send_checked<H: VoiceHost>(s: &mut H) {
    if let Some((session, text)) = s.voice_mut().check.take() {
        hold_back(s, None);
        s.voice_mut().said.clone_from(&text);
        // How much they had heard of the answer was told at once.
        deliver(s, &session, Said { text, heard: None, follows: false });
    }
}

/// The words that waited go into the text box of their thread.
fn put_away<H: VoiceHost>(s: &mut H, tx: &mut Tx) {
    if let Some((session, text)) = s.voice_mut().check.take() {
        hold_back(s, None);
        keep(s, &session, text, tx);
    }
}

/// The user wants to change the words that waited, so the text box comes back with them.
fn change_checked<H: VoiceHost>(s: &mut H, tx: &mut Tx) {
    if let Some((session, text)) = s.voice_mut().check.take() {
        hold_back(s, None);
        insert(s, &session, text, tx);
        stop(s, &session, tx);
    }
}

/// Puts words that weren't sent into the text box of the thread that they were said in.
fn keep<H: VoiceHost>(s: &mut H, session: &str, text: String, tx: &mut Tx) {
    if s.store().is_gone(session) {
        return s.say(format!("This conversation is gone, so what you said wasn't sent: {text}"));
    }
    let name = s.name(session);
    insert(s, session, text, tx);
    s.say(format!("What you said last in \u{201c}{name}\u{201d} wasn't sent. It stands in the text box there."));
}

fn insert<H: VoiceHost>(s: &mut H, session: &str, text: String, tx: &mut Tx) {
    if s.store().is_gone(session) {
        return s.say(format!("This conversation is gone, so what you said wasn't sent: {text}"));
    }
    s.insert(session, Insert::Text(text), tx);
}

fn send<H: VoiceHost>(s: &mut H, session: &str, said: Said) {
    if !std::mem::replace(&mut s.voice_mut().agent_knows, true) {
        tell_agent(s, session, LISTENED_TO, "Voice is on");
    }
    send_words(s, session, said);
}

fn send_words<H: VoiceHost>(s: &mut H, session: &str, said: Said) {
    if said.follows {
        return go_on(s, session, said.text);
    }
    if let Some(heard) = &said.heard {
        tell_agent(s, session, &heard.note(), "Talked over the answer");
    }
    send_message(s, session, said.text);
}

fn send_message<H: VoiceHost>(s: &mut H, session: &str, text: String) {
    let prompt = Prompt { id: s.message_id(), text, ..Prompt::default() };
    remember(s, session, &prompt);
    s.send(Command::Send { session: session.to_owned(), prompt, when: When::Now });
}

fn remember<H: VoiceHost>(s: &mut H, session: &str, prompt: &Prompt) {
    s.voice_mut().last = Some(Sent { session: session.to_owned(), message: prompt.id.clone() });
}

/// The user goes on with their last message. It becomes one, if the agent hasn't read it yet. Otherwise both the agent and
/// the chat say that the next one belongs to it.
fn go_on<H: VoiceHost>(s: &mut H, session: &str, text: String) {
    if let Some(joining) = s.voice_mut().joining.as_mut().filter(|joining| joining.sent.session == session) {
        return joining.more.push(text);
    }
    // As it stands there now, because the user can have changed it meanwhile.
    let waits = s.voice().last.as_ref().filter(|last| last.session == session).and_then(|last| {
        let waiting = &s.store().talk(session)?.waiting;
        waiting.iter().map(|waiting| &waiting.message).find(|message| message.id == last.message)
    });
    let Some(message) = waits else { return go_on_apart(s, session, text) };
    // Hex writes dots where a sentence stops in the middle.
    let before = message.text.trim_end().trim_end_matches("...").trim_end_matches('…');
    let (message, whole) = (message.id.clone(), format!("{before} {text}"));
    let ticket = s.send(Command::Rewrite { session: session.to_owned(), message: message.clone(), text: whole });
    let sent = Sent { session: session.to_owned(), message };
    s.voice_mut().joining = Some(Joining { ticket, sent, added: text, more: Vec::new() });
}

fn go_on_apart<H: VoiceHost>(s: &mut H, session: &str, text: String) {
    tell_agent(s, session, GOES_ON, "Goes on with the message before");
    send_message(s, session, text);
}

/// The message was changed, or the agent was quicker.
fn joined<H: VoiceHost>(s: &mut H, ticket: Ticket, done: bool) {
    let voice = s.voice_mut();
    let Some(joining) = voice.joining.take_if(|joining| joining.ticket == ticket) else { return };
    let session = joining.sent.session.clone();
    if done {
        voice.last = Some(joining.sent);
    } else {
        go_on_apart(s, &session, joining.added);
    }
    for text in joining.more {
        go_on(s, &session, text);
    }
}

/// The first words of a new conversation. There is none yet that the agent could be told anything in, so it stands in
/// front of them.
fn start<H: VoiceHost>(s: &mut H, session: &str, text: String) {
    let Some(draft) = s.draft(session) else {
        return s.say(format!("This conversation is gone, so what you said wasn't sent: {text}"));
    };
    let voice = s.voice_mut();
    voice.agent_knows = true;
    voice.starting.insert(session.to_owned(), Vec::new());
    let prompt = Prompt { id: s.message_id(), text: format!("{LISTENED_TO}\n\n{text}"), ..Prompt::default() };
    remember(s, session, &prompt);
    s.send(Command::Start(Box::new(Start {
        session: session.to_owned(),
        place: types::agents::Place::Folder(draft.directory),
        parent: None,
        permissions: None,
        prompt,
    })));
}

/// Takes in what the store doesn't keep.
pub fn hear<H: VoiceHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    match update {
        Update::Done(ticket) => joined(s, *ticket, true),
        Update::Refused { ticket, .. } => joined(s, *ticket, false),
        _ => {}
    }
    let Update::NotSent { session, message, .. } = update else { return };
    if let Some(joining) = s.voice_mut().joining.take_if(|joining| joining.sent.message == *message) {
        // It goes back to the text box with what was added. What they said since goes there too.
        joining.more.into_iter().for_each(|text| keep(s, session, text, tx));
    }
    let is_open = s.voice().session.as_ref() == Some(session);
    if is_open {
        // The window says why, and the agent has nothing to answer.
        s.ask_voice(Ask::Idle);
    }
    if let Some(later) = s.voice_mut().starting.remove(session) {
        // It didn't begin, so the next words can try again. What came after the first goes where that went.
        if is_open {
            s.voice_mut().agent_knows = false;
        }
        for Said { text, .. } in later {
            keep(s, session, text, tx);
        }
    }
}

/// Takes in what the tracker says. Nothing of it is about the voice.
pub fn hear_tracker<H: VoiceHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: VoiceHost>(s: &mut H, tx: &mut Tx) -> bool {
    if !std::mem::replace(&mut s.voice_mut().restored, true)
        && let Some(left) = s.kept(KEPT).cloned()
    {
        match serde_json::from_value(left.clone()) {
            Ok(words) => {
                s.voice_mut().check = words;
                put_away(s, tx);
            }
            Err(why) => {
                s.keep(KEPT, serde_json::Value::Null);
                s.say(format!("Something you said wasn't sent, and it can't be read any more ({why}): {left}"));
            }
        }
    }
    let is_known = |session: &&String| s.store().session(session).is_some() || s.store().is_gone(session);
    let started: Vec<String> = s.voice().starting.keys().filter(is_known).cloned().collect();
    for session in started {
        let later = s.voice_mut().starting.remove(&session).expect("it was just there");
        if s.store().is_gone(&session) {
            later.into_iter().for_each(|said| keep(s, &session, said.text, tx));
            continue;
        }
        // Its first message said already that it is listened to, whatever is known in the thread that is open now.
        for said in later {
            send_words(s, &session, said);
        }
        if s.voice().session.as_ref() != Some(&session) {
            tell_agent(s, &session, READ_AGAIN, "Voice is off");
        }
    }
    let Some(session) = s.voice().session.clone() else { return false };
    if s.store().is_gone(&session) {
        s.voice_mut().agent_knows = false;
        stop(s, &session, tx);
        return true;
    }
    let mut followed = std::mem::take(&mut s.voice_mut().followed);
    let asks = followed.look(s.store(), &session);
    s.voice_mut().followed = followed;
    for ask in asks {
        s.ask_voice(ask);
    }
    false
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: VoiceHost>(s: &mut H, key: &KeyEvent, _: &mut Tx) -> bool {
    let holds = key.key == HOLD && can_hold(s);
    if holds {
        hold(s, true);
    }
    holds
}

/// The same for a key that was let go, from `El::on_key_up` at the root of the window.
pub fn key_up<H: VoiceHost>(s: &mut H, key: &KeyEvent, _: &mut Tx) -> bool {
    let held = key.key == HOLD && s.voice().held;
    if held {
        hold(s, false);
    }
    held
}

/// The window got or lost the focus. A key that is let go elsewhere is never told, so that counts as letting go.
pub fn focus<H: VoiceHost>(s: &mut H, focused: bool) {
    if !focused {
        hold(s, false);
    }
}

fn can_hold<H: VoiceHost>(s: &H) -> bool {
    let voice = s.voice();
    voice.session.is_some() && voice.setup.as_ref().is_some_and(|setup| setup.choices.hold)
}

fn hold<H: VoiceHost>(s: &mut H, down: bool) {
    // A key that is held repeats itself.
    if std::mem::replace(&mut s.voice_mut().held, down) != down {
        s.ask_voice(Ask::Hold { down });
    }
}
