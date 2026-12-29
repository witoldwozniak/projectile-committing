//! How the window and the program `voice` talk to each other: a JSON object on each line, [`Ask`] from the window and
//! [`Tell`] back. `examples.json` has one of each, and both sides are tested against it.
//!
//! The program ends when its input ends, so it never outlives the window.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[cfg(not(target_arch = "wasm32"))]
pub mod one;
#[cfg(not(target_arch = "wasm32"))]
mod program;
#[cfg(not(target_arch = "wasm32"))]
pub use program::Program;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Begins to listen, or goes on after [`State::Paused`]. `to` names the thread, and comes back with whatever is said
    /// from now on. Another thread needs [`Ask::Stop`] first. While the screen is locked it is refused with
    /// [`Tell::Locked`]. `pressed`: the user asked for it just now, so somebody is there.
    Listen {
        to: String,
        pressed: bool,
        /// What the thread is called, for another window that is asked to listen meanwhile.
        name: String,
        /// Also when another window listens: it stops then. Without this, that is refused with [`Tell::Elsewhere`].
        take: bool,
    },
    /// Closes the microphone and stops the voice. What the user has begun to say still comes as a [`Tell::Turn`].
    Stop,
    /// The key that is held to talk, instead of waiting for the end of a sentence. The microphone is open only while it is
    /// held.
    Hold {
        down: bool,
    },
    /// More of an answer, as the agent wrote it. It can have several parts, with work between them.
    Answer {
        answer: String,
        part: usize,
        text: String,
    },
    /// Nothing more comes of this part.
    AnswerDone {
        answer: String,
        part: usize,
    },
    /// The agent has finished its work, so nothing more comes that was waited for.
    Idle,
    /// What the agent is doing. It is said only when nothing was heard for a while.
    Doing {
        what: Doing,
    },
    /// Reads out, before anything else, what the agent waits for. The user can't answer it by voice.
    Read {
        what: Reading,
    },
    /// Says nothing more of what is waiting to be said.
    Quiet,
    /// The user has decided on the screen what becomes of the words that they had to check, so they aren't asked any more.
    Settled,
    Choose {
        choices: Choices,
    },
    /// Downloads a voice, or [`LISTENING`]. The window shows the licenses first and names them here, so nothing is
    /// downloaded that the user hasn't seen the license of.
    Install {
        what: String,
        licenses: Vec<String>,
    },
    /// Ends the download of `what`. What of it is complete stays.
    Cancel {
        what: String,
    },
    /// Deletes a voice's files that no other voice uses. One that the user added is forgotten too.
    Remove {
        voice: String,
    },
    /// Adds a voice, in the format of `crates/voice/voices.json`.
    Add {
        voice: serde_json::Value,
    },
    /// Says a sentence in that voice, and measures how long it takes.
    Sample {
        voice: String,
    },
}

/// What an agent is doing, as roughly as one wants to hear it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    Running,
    Reading,
    Changing,
    /// In the web or elsewhere outside.
    Searching,
    /// Another agent does it.
    Delegating,
    Working,
}

impl Doing {
    pub const ALL: [Doing; 6] =
        [Doing::Running, Doing::Reading, Doing::Changing, Doing::Searching, Doing::Delegating, Doing::Working];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    Approval {
        /// Such as the command that wants to run.
        of: String,
        /// Whether that is only its beginning.
        cut: bool,
    },
    Question {
        text: String,
        cut: bool,
    },
}

/// The models that hear: when someone speaks and when they have finished. Everybody needs them.
pub const LISTENING: &str = "listening";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tell", rename_all = "snake_case")]
pub enum Tell {
    /// First of all, and after each change.
    Setup {
        choices: Choices,
        listening: Files,
        voices: Vec<Voice>,
    },
    State {
        state: State,
    },
    /// The microphone was opened or closed.
    Microphone {
        open: bool,
    },
    /// What the user said, once they have finished, with the `to` of the [`Ask::Listen`] that it began under. It can
    /// come after that thread was left. `heard` is there when they talked over an answer.
    Turn {
        to: String,
        text: String,
        heard: Option<Heard>,
        /// Words can be missing at its beginning, and that can be a "don't". So the user has to look at it before it is sent.
        /// They are also asked aloud, which ends with [`Tell::Checked`] if they answer that.
        check: bool,
        /// It began soon after the last one, before anything was said, so it goes on with that. A pause can have ended a
        /// sentence too soon.
        follows: bool,
    },
    /// The user said whether the last words with `check` may be sent. It comes only after they heard those words.
    Checked {
        send: bool,
    },
    /// The user started to talk over the answer, and the voice stopped.
    Interrupted {
        heard: Heard,
    },
    /// It was no one after all, and the voice goes on.
    WentOn,
    /// The user talked for longer than one turn may be. What they said is sent, and the microphone is closed.
    TooLong,
    /// The screen was locked, so the conversation has ended. It doesn't begin again by itself.
    Locked,
    /// Another window listens, for the thread with this name. Only one does, or everything would go to two agents.
    /// `dictates`: the user dictates there, and it has no name.
    Elsewhere {
        name: String,
        dictates: bool,
    },
    /// Another window listens now, because the user asked for it there, or dictates. The conversation has ended here.
    Moved {
        dictates: bool,
    },
    /// Nobody pressed anything, and this desktop doesn't say whether the screen is locked. So the microphone stays closed
    /// until the user asks for it.
    Unsure,
    Installing {
        what: String,
        done: u64,
        total: u64,
    },
    /// The download of `what` is over, whether it is complete, failed or was cancelled.
    InstallEnded {
        what: String,
    },
    /// Something the user has to know. Never swallowed.
    Problem {
        text: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Off,
    Starting,
    Listening,
    /// The user talks.
    Hearing,
    /// The user has finished, and nothing is there to be said yet.
    Thinking,
    /// Whoever talks now interrupts it.
    Speaking,
    /// It speaks, and talking doesn't interrupt it: because a key is held to talk, or because it can't tell its own voice in
    /// this room from the user's yet. A turn that the user begins meanwhile has `check`, and a word or
    /// two alone can stay without effect. [`Ask::Quiet`] and the key stop it.
    OnlySpeaking,
    /// The microphone is closed until the next [`Ask::Listen`].
    Paused,
}

/// How much of an answer came out of the speaker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    pub answer: String,
    pub text: String,
}

impl Heard {
    /// What the agent is told, in front of the user's words.
    pub fn note(&self) -> String {
        if self.text.is_empty() {
            return "[The user talked over your last answer before they heard any of it.]".into();
        }
        format!("[The user talked over your last answer. All they heard of it was: \"{}\"]", self.text)
    }
}

/// What an agent is told when its thread is switched to voice.
pub const LISTENED_TO: &str = "[The user has switched to voice: your answers are read out to them, and what they say is \
     written down by speech recognition, so a word can be wrong. Say the point in a few short sentences, in the \
     language the user speaks, the way one talks. Code, tables and long lists aren't read out. The user sees them on \
     the screen.]";

/// What it is told when it has read a message already, and the user goes on with it.
pub const GOES_ON: &str = "[The next message goes on with the user's last one. A pause ended that too soon, so read both as \
     one.]";

/// What it is told when the voice is switched off again.
pub const READ_AGAIN: &str = "[The user has switched voice off and reads your answers again.]";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// The voice for each language, such as `en`. A language that isn't here has the voice it starts with.
    pub voices: BTreeMap<String, String>,
    /// The language the user speaks, or none to tell it from the words.
    pub language: Option<String>,
    pub patience: Patience,
    /// A key is held to talk.
    pub hold: bool,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices { voices: BTreeMap::new(), language: None, patience: Patience::Normal, hold: false }
    }
}

/// How long a pause may be until it counts as the end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Patience {
    Quick,
    #[default]
    Normal,
    Patient,
}

/// What has to be downloaded.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Files {
    pub installed: bool,
    /// What is still missing, in bytes.
    pub missing: u64,
    pub licenses: Vec<License>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct License {
    /// Such as `Apache-2.0`.
    pub name: String,
    /// What it is for.
    pub of: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// The language it speaks, such as `pl`.
    pub language: String,
    pub files: Files,
    /// Whether it speaks this language now, by choice or because it starts with it.
    pub chosen: bool,
    /// Whether it is far too slow without a graphics card.
    pub graphics: bool,
    /// Whether the user added it.
    pub added: bool,
    /// What it did on this computer. None until it has spoken.
    pub measured: Option<Measured>,
    /// Whether that is enough for a conversation.
    pub keeps_up: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    /// Seconds until it began.
    pub begins: f32,
    /// Seconds of speech that it makes in one second.
    pub speed: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct Examples {
        ask: Vec<Ask>,
        tell: Vec<Tell>,
    }

    #[test]
    fn the_examples_are_what_the_programs_say() {
        let text = include_str!("../examples.json");
        let examples: Examples = serde_json::from_str(text).unwrap();
        let written: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_value(&examples).unwrap(), written);
        // A new kind needs an example.
        let kinds = |list: &serde_json::Value, key: &str| {
            let mut kinds: Vec<String> =
                list.as_array().unwrap().iter().map(|one| one[key].as_str().unwrap().to_owned()).collect();
            kinds.dedup();
            kinds.len()
        };
        assert_eq!((kinds(&written["ask"], "ask"), kinds(&written["tell"], "tell")), (16, 15));
    }

    #[test]
    fn the_agent_is_told_what_was_heard() {
        let heard = Heard { answer: "a".into(), text: "The tests pass.".into() };
        assert!(heard.note().contains("was: \"The tests pass.\""));
        assert!(Heard { text: String::new(), ..heard }.note().contains("before they heard any"));
    }
}
