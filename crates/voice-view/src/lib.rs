//! What the window shows of a conversation by voice: a bar in the place of the text box, and the settings of the voices.
//! It also follows the thread and hands the program `voice` what there is to say. That program listens and speaks, and
//! is described in `crates/voice/README.md`. This crate belongs to the "Voice" part of docs/plan.md.
//!
//! The window starts the program with [`voice_wire::Program`], gives what it tells to [`hear_voice`], and carries what
//! this part asks to it ([`VoiceHost::ask_voice`]).

use host::Host;
use rune::{Key, KeyEvent, Tx};
use types::agents::{Command, Prompt, Start, When};
use types::{Update, tracker};
use voice_wire::{Ask, Choices, Files, Heard, LISTENED_TO, READ_AGAIN, Tell, Voice};

mod bar;
mod follow;
mod scenes;
mod settings;

pub use bar::{button, view};
pub use follow::Followed;
pub use scenes::scenes;
pub use settings::settings;

/// The key that is held to talk, when the user chose that.
pub const HOLD: Key = Key::Function(9);

#[derive(Default)]
pub struct State {
    /// The thread that is switched to voice. Only one at a time, because there is one microphone.
    session: Option<String>,
    now: voice_wire::State,
    /// Whether the agent knows that it is listened to.
    agent_knows: bool,
    followed: Followed,
    setup: Option<Setup>,
    /// What the user said last, and what they heard of the answer that they talked over.
    said: String,
    heard: Option<Heard>,
    held: bool,
    /// Whether the settings stand over the bar.
    open: bool,
    /// What is about to be downloaded, once its license was seen.
    agreeing: Option<String>,
    installing: Option<(String, u64, u64)>,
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
}

/// The window, as this part sees it.
pub trait VoiceHost: Host {
    fn voice(&self) -> &State;
    fn voice_mut(&mut self) -> &mut State;
    /// Asks the program `voice`, and starts it first if it doesn't run. What goes wrong is told to the person.
    fn ask_voice(&mut self, ask: Ask);
}

/// Switches `session` to voice, or back.
pub fn switch<H: VoiceHost>(s: &mut H, session: &str) {
    let before = s.voice().session.clone();
    if let Some(before) = &before {
        stop(s, before);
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
        s.ask_voice(Ask::Listen);
    }
}

fn stop<H: VoiceHost>(s: &mut H, session: &str) {
    s.ask_voice(Ask::Stop);
    if std::mem::take(&mut s.voice_mut().agent_knows) {
        tell_agent(s, session, READ_AGAIN, "Voice is off");
    }
    let voice = s.voice_mut();
    voice.session = None;
    voice.heard = None;
    voice.said.clear();
    (voice.held, voice.open) = (false, false);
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
pub fn hear_voice<H: VoiceHost>(s: &mut H, tell: Tell) {
    match tell {
        Tell::Setup { choices, listening, voices } => {
            let was_ready = s.voice().setup.as_ref().is_some_and(Setup::is_ready);
            let setup = Setup { choices, listening, voices };
            let ready = setup.is_ready();
            s.voice_mut().setup = Some(setup);
            if s.voice().session.is_some() && s.voice().now == voice_wire::State::Off {
                if ready && !was_ready {
                    s.voice_mut().open = false;
                    s.ask_voice(Ask::Listen);
                } else if !ready {
                    s.voice_mut().open = true;
                }
            }
        }
        Tell::State { state } => s.voice_mut().now = state,
        Tell::Turn { text, heard } => turn(s, text, heard),
        Tell::Interrupted { heard } => s.voice_mut().heard = Some(heard),
        Tell::WentOn => s.voice_mut().heard = None,
        Tell::Installing { what, done, total } => s.voice_mut().installing = Some((what, done, total)),
        Tell::Problem { text } => s.say(text),
    }
    let voice = s.voice_mut();
    if let (Some((what, ..)), Some(setup)) = (&voice.installing, &voice.setup) {
        let files = setup.voices.iter().find(|voice| voice.id == *what).map(|voice| &voice.files);
        if files.unwrap_or(&setup.listening).installed {
            voice.installing = None;
        }
    }
}

/// The user has said something: it goes to the agent like a message that was typed, also into its running work.
fn turn<H: VoiceHost>(s: &mut H, text: String, heard: Option<Heard>) {
    let Some(session) = s.voice().session.clone() else { return };
    let new = s.store().session(&session).is_none();
    if !std::mem::replace(&mut s.voice_mut().agent_knows, true) {
        tell_agent(s, &session, LISTENED_TO, "Voice is on");
    }
    if let Some(heard) = &heard {
        tell_agent(s, &session, &heard.note(), "Talked over the answer");
    }
    let voice = s.voice_mut();
    voice.said.clone_from(&text);
    voice.heard = heard;
    let mut prompt = Prompt { id: s.message_id(), text, ..Prompt::default() };
    if !new {
        s.send(Command::Send { session, prompt, when: When::Now });
        return;
    }
    let Some(draft) = s.draft(&session) else {
        return s.say(format!("This conversation is gone, so what you said wasn't sent: {}", prompt.text));
    };
    // There is no conversation yet that could be told apart from the message.
    prompt.text = format!("{LISTENED_TO}\n\n{}", prompt.text);
    s.send(Command::Start(Box::new(Start {
        session,
        place: types::agents::Place::Folder(draft.directory),
        parent: None,
        permissions: None,
        prompt,
    })));
}

/// Takes in what the store doesn't keep.
pub fn hear<H: VoiceHost>(s: &mut H, update: &Update, _: &mut Tx) {
    if let Update::NotSent { session, .. } = update
        && s.voice().session.as_ref() == Some(session)
    {
        // The window says why, and the agent has nothing to answer.
        s.ask_voice(Ask::Idle);
    }
}

/// Takes in what the tracker says. Nothing of it is about the voice.
pub fn hear_tracker<H: VoiceHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: VoiceHost>(s: &mut H, _: &mut Tx) -> bool {
    let Some(session) = s.voice().session.clone() else { return false };
    if s.store().is_gone(&session) {
        s.voice_mut().agent_knows = false;
        stop(s, &session);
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
