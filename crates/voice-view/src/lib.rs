//! What the window shows of a conversation by voice: a bar in the place of the text box, and the settings of the voices.
//! It also follows the thread and hands the program `voice` what there is to say. That program listens and speaks, and
//! is described in `crates/voice/README.md`. This crate belongs to the "Voice" part of docs/plan.md.
//!
//! The window starts the program with [`voice_wire::Program`], gives what it tells to [`hear_voice`], and carries what
//! this part asks to it ([`VoiceHost::ask_voice`]). It also tells [`focus`] whenever the window gets or loses the focus.

use std::collections::BTreeMap;

use host::{Host, Insert};
use rune::{Key, KeyEvent, Tx};
use types::agents::{Command, Prompt, Start, When};
use types::{Update, tracker};
use voice_wire::{Ask, Choices, Files, Heard, LISTENED_TO, READ_AGAIN, Tell, Voice};

mod bar;
mod follow;
mod joining;
mod missing;
mod scenes;
mod settings;
#[cfg(feature = "live")]
pub mod testing;

pub use bar::{button, sign, view};
pub use follow::Followed;
pub use missing::card;
pub use scenes::scenes;
pub use settings::{settings, words};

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
    /// What was sent by voice last, in case the user goes on with it.
    messages: joining::Messages,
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
    held: Option<By>,
    /// What was held for as long as one message can be. Until it was let go, it counts for nothing: something may lie on it.
    stuck: Vec<By>,
    /// Another window listens, for the thread with this name, or without one because the user dictates there.
    elsewhere: Option<Option<String>>,
    /// Whether the settings stand over the bar.
    open: bool,
    /// What is about to be downloaded, once its license was seen.
    agreeing: Option<String>,
    installing: Option<(String, u64, u64)>,
    /// The program wasn't there when it was looked for last.
    missing: Option<missing::Missing>,
}

/// Something for the agent.
#[derive(Clone, Debug)]
struct Said {
    text: String,
    heard: Option<Heard>,
    /// It goes on with what was sent before.
    follows: bool,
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

    /// The thread where a card says that voice isn't installed.
    pub fn card(&self) -> Option<&str> {
        self.missing.as_ref()?.card()
    }

    /// Whether the user or the agent talks right now, so that nothing else should make a sound.
    pub fn talks(&self) -> bool {
        use voice_wire::State::{Hearing, OnlySpeaking, Speaking};
        matches!(self.now, Hearing | Speaking | OnlySpeaking)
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
    /// The folder where the program `voice` has to be, when it isn't there.
    fn lacks_program(&self) -> Option<String>;
    /// Opens the settings where the voices are.
    fn voice_settings(&mut self, tx: &mut Tx) {
        self.go(host::Place::Settings, tx);
    }
    /// The message with these words of the user's for `session`. The window adds who answers and with what, as it was picked
    /// beside the text box.
    fn message(&mut self, _session: &str, text: String) -> Prompt {
        Prompt { id: self.message_id(), text, ..Prompt::default() }
    }
}

/// Switches `session` to voice, or back.
pub fn switch<H: VoiceHost>(s: &mut H, session: &str, tx: &mut Tx) {
    let before = s.voice().session.clone();
    // Switching off always works, also when somebody removed the program meanwhile.
    if before.as_deref() != Some(session) && !missing::is_there(s, Some(session)) {
        return;
    }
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
    voice.listening = Some(format!("{} {session}", voice.count));
    ask_to_listen(s, pressed, false);
}

/// The user asks for it after the microphone was closed: they had talked for very long, or nobody knew whether they are
/// there. `take`: another window listens, and has to stop.
fn listen_again<H: VoiceHost>(s: &mut H, take: bool) {
    ask_to_listen(s, true, take);
}

fn ask_to_listen<H: VoiceHost>(s: &mut H, pressed: bool, take: bool) {
    let voice = s.voice_mut();
    (voice.unsure, voice.elsewhere) = (false, None);
    let Some((to, session)) = voice.listening.clone().zip(voice.session.clone()) else { return };
    let name = s.name(&session);
    s.ask_voice(Ask::Listen { to, pressed, name, take });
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
    (voice.held, voice.open, voice.unsure, voice.elsewhere) = (None, false, false, None);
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

/// Ends the conversation by voice, whichever thread it is in.
pub fn end<H: VoiceHost>(s: &mut H, tx: &mut Tx) {
    if let Some(session) = s.voice().session.clone() {
        stop(s, &session, tx);
    }
}

/// Takes in what the program `voice` tells.
pub fn hear_voice<H: VoiceHost>(s: &mut H, tell: Tell, tx: &mut Tx) {
    restore(s, tx);
    match tell {
        Tell::Setup { choices, listening, voices } => {
            // While nobody knew it, `switch` took it for ready and has asked already.
            let was_ready = s.voice().setup.as_ref().is_none_or(Setup::is_ready);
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
        Tell::Checked { send: true } => send_checked(s, tx),
        Tell::Checked { send: false } => put_away(s, tx),
        Tell::Interrupted { heard } => s.voice_mut().heard = Some(heard),
        Tell::WentOn => s.voice_mut().heard = None,
        Tell::TooLong => {
            // The key has to be pressed again. One that is still held repeats itself.
            let voice = s.voice_mut();
            voice.stuck.extend(voice.held.take());
            s.say("You talked for as long as one message can be. It was sent, and the microphone is closed.".into());
        }
        Tell::Locked => {
            if let Some(session) = s.voice().session.clone() {
                stop(s, &session, tx);
                s.say("The screen was locked, so voice was switched off.".into());
            }
        }
        Tell::Elsewhere { name, dictates } => {
            s.voice_mut().elsewhere = s.voice().session.is_some().then_some((!dictates).then_some(name));
        }
        Tell::Moved { dictates } => {
            if let Some(session) = s.voice().session.clone() {
                stop(s, &session, tx);
                let why = if dictates { "You dictate in another window" } else { "Another window listens now" };
                s.say(format!("{why}, so voice was switched off here."));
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
    deliver(s, session, said, tx);
}

/// Sends what was said to the agent.
fn deliver<H: VoiceHost>(s: &mut H, session: &str, said: Said, tx: &mut Tx) {
    if s.store().session(session).is_some() {
        send(s, session, said, tx);
    } else if let Some(later) = s.voice_mut().starting.get_mut(session) {
        later.push(said);
    } else {
        start(s, session, said.text, tx);
    }
}

/// The name under which the window keeps the words that wait, in case it is closed.
const KEPT: &str = "voice";

fn hold_back<H: VoiceHost>(s: &mut H, words: Option<(String, String)>) {
    s.voice_mut().check = words;
    save(s);
}

/// Keeps all that was said and is neither with the agent nor in a text box.
fn save<H: VoiceHost>(s: &mut H) {
    let voice = s.voice();
    let on_its_way = voice.messages.iter().filter_map(|(session, sent)| Some((session.clone(), sent.words()?)));
    let words: Vec<(String, String)> = voice.check.iter().cloned().chain(on_its_way).collect();
    let words = serde_json::to_value(&words).expect("texts can be written");
    // Every call writes a file.
    if s.kept(KEPT).map_or(words != serde_json::json!([]), |kept| *kept != words) {
        s.keep(KEPT, words);
    }
}

/// The user has seen or heard the words that waited, and wants them sent.
fn send_checked<H: VoiceHost>(s: &mut H, tx: &mut Tx) {
    if let Some((session, text)) = s.voice_mut().check.take() {
        hold_back(s, None);
        s.voice_mut().said.clone_from(&text);
        // How much they had heard of the answer was told at once.
        deliver(s, &session, Said { text, heard: None, follows: false }, tx);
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

fn send<H: VoiceHost>(s: &mut H, session: &str, said: Said, tx: &mut Tx) {
    if !std::mem::replace(&mut s.voice_mut().agent_knows, true) {
        tell_agent(s, session, LISTENED_TO, "Voice is on");
    }
    send_words(s, session, said, tx);
}

fn send_words<H: VoiceHost>(s: &mut H, session: &str, said: Said, tx: &mut Tx) {
    if let Some(heard) = &said.heard {
        tell_agent(s, session, &heard.note(), "Talked over the answer");
    }
    // Something that is still on its way may not be overtaken.
    if said.follows || s.voice().messages.get(session).is_some_and(joining::Sent::is_open) {
        return joining::go_on(s, session, said.text, tx);
    }
    send_message(s, session, said.text);
}

fn send_message<H: VoiceHost>(s: &mut H, session: &str, text: String) {
    let prompt = s.message(session, text);
    remember(s, session, &prompt);
    s.send(Command::Send { session: session.to_owned(), prompt, when: When::Now });
}

fn remember<H: VoiceHost>(s: &mut H, session: &str, prompt: &Prompt) {
    s.voice_mut().messages.insert(session.to_owned(), joining::Sent::new(prompt.id.clone()));
}

/// The first words of a new conversation. There is none yet that the agent could be told anything in, so it stands in
/// front of them.
fn start<H: VoiceHost>(s: &mut H, session: &str, text: String, tx: &mut Tx) {
    let Some(draft) = s.draft(session) else {
        return s.say(format!("This conversation is gone, so what you said wasn't sent: {text}"));
    };
    if !s.may_begin(session, tx) {
        // The window says why.
        return insert(s, session, text, tx);
    }
    let voice = s.voice_mut();
    voice.agent_knows = true;
    voice.starting.insert(session.to_owned(), Vec::new());
    let title = s.starts_as(session);
    let prompt = s.message(session, format!("{LISTENED_TO}\n\n{text}"));
    remember(s, session, &prompt);
    s.send(Command::Start(Box::new(Start {
        session: session.to_owned(),
        place: types::agents::Place::Folder(draft.directory),
        parent: None,
        title,
        permissions: prompt.permissions,
        prompt,
    })));
}

/// Whether this part tells the user itself what becomes of `update`, a command of its own that was refused.
pub fn shows_itself<H: VoiceHost>(s: &H, update: &Update) -> bool {
    matches!(update, Update::Refused { ticket, .. } if joining::asked(s, *ticket))
}

/// Takes in what the store doesn't keep.
///
/// It needs every update of the adapter, once the store has it. What the user says after a pause is sent only when
/// `Update::Sent` came for the message before, and goes into the text box otherwise. The tickets in `Update::Done` and
/// `Update::Refused` are those that `Host::send` gave.
pub fn hear<H: VoiceHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    joining::hear(s, update, tx);
    let Update::NotSent { session, .. } = update else { return };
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

/// What an earlier window kept goes into the text boxes. Once, before this one keeps anything itself.
fn restore<H: VoiceHost>(s: &mut H, tx: &mut Tx) {
    if !std::mem::replace(&mut s.voice_mut().restored, true)
        && let Some(left) = s.kept(KEPT).cloned()
    {
        match serde_json::from_value(left.clone()) {
            Ok(all) => {
                let all: Vec<(String, String)> = all;
                save(s);
                all.into_iter().for_each(|(session, text)| keep(s, &session, text, tx));
            }
            Err(why) => {
                save(s);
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
            send_words(s, &session, said, tx);
        }
        if s.voice().session.as_ref() != Some(&session) {
            tell_agent(s, &session, READ_AGAIN, "Voice is off");
        }
    }
}

/// Runs before each frame, whether a thread is switched to voice or not. Returns whether something changed that is drawn,
/// or something that was said still waits, so that the window is drawn again.
///
/// `Host::keep` holds what was said and is neither with the agent nor in a text box. The first `poll` of the next window
/// puts it into the text boxes.
pub fn poll<H: VoiceHost>(s: &mut H, tx: &mut Tx) -> bool {
    restore(s, tx);
    let waits = joining::poll(s, tx);
    let Some(session) = s.voice().session.clone() else { return waits };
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
    waits
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: VoiceHost>(s: &mut H, key: &KeyEvent, _: &mut Tx) -> bool {
    let holds = key.key == HOLD && can_hold(s);
    if holds {
        hold(s, By::Key);
    }
    holds
}

/// The same for a key that was let go, from `El::on_key_up` at the root of the window.
pub fn key_up<H: VoiceHost>(s: &mut H, key: &KeyEvent, _: &mut Tx) -> bool {
    let by = if key.key == HOLD {
        By::Key
    } else if is_space(key) {
        By::Space
    } else {
        return false;
    };
    let_go(s, by)
}

/// The window got or lost the focus. A key that is let go elsewhere is never told, so that counts as letting go.
pub fn focus<H: VoiceHost>(s: &mut H, focused: bool) {
    if !focused && s.voice_mut().held.take().is_some() {
        s.ask_voice(Ask::Hold { down: false });
    }
}

fn can_hold<H: VoiceHost>(s: &H) -> bool {
    let voice = s.voice();
    voice.session.is_some() && voice.setup.as_ref().is_some_and(|setup| setup.choices.hold)
}

/// What is held to talk. Only letting go of the same ends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// [`HOLD`], anywhere in the window.
    Key,
    /// Space, while the button has the keyboard.
    Space,
    /// The pointer on the button.
    Pointer,
}

fn is_space(key: &KeyEvent) -> bool {
    matches!(&key.key, Key::Text(text) if text == " ")
}

fn hold<H: VoiceHost>(s: &mut H, by: By) {
    let voice = s.voice_mut();
    // A key that is held repeats itself.
    if voice.held.is_some() || voice.stuck.contains(&by) {
        return;
    }
    voice.held = Some(by);
    s.ask_voice(Ask::Hold { down: true });
}

/// Returns whether it was held.
fn let_go<H: VoiceHost>(s: &mut H, by: By) -> bool {
    let voice = s.voice_mut();
    let was_stuck = voice.stuck.contains(&by);
    voice.stuck.retain(|stuck| *stuck != by);
    let held = voice.held == Some(by);
    if held {
        voice.held = None;
        s.ask_voice(Ask::Hold { down: false });
    }
    held || was_stuck
}
