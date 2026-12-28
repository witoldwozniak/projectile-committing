//! The microphone and the speaker, through PipeWire's own program `pw-cat`. It is there on every desktop with PipeWire,
//! follows the devices that the user picks in the system, and needs nothing at build time.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Sender, TryRecvError, channel};
use std::sync::{Arc, OnceLock};
use std::thread;

use serde_json::Value;

use crate::talk::{SPEAKS, SPOKEN_FRAME};

/// What the devices do, in the order in which they do it. A piece is always 10 ms at [`SPEAKS`].
#[derive(Debug)]
pub enum Sound {
    Heard(Vec<f32>),
    /// This went to the speaker. `asked` is false for the silence it puts in when there was nothing to play in time.
    /// Without knowing exactly what was played and when, its echo can't be found.
    Played {
        sound: Vec<f32>,
        asked: bool,
    },
    Failed(String),
}

/// Takes what the devices do, and says whether anybody still listens.
pub type Hear = Box<dyn Fn(Sound) -> bool + Send>;

pub trait Devices {
    /// Opens the speaker. It gets silence until something is played. `hear` is called from another thread.
    fn speaker(&self, hear: Hear) -> Result<Box<dyn Speaker>, String>;
    /// Opens the microphone, until what this gives back is dropped.
    fn microphone(&self, hear: Hear) -> Result<Box<dyn Microphone>, String>;
    /// Calls `locked` whenever the screen is locked, from another thread.
    fn watch_lock(&self, locked: Box<dyn Fn() + Send + Sync>) -> Result<(), String>;
    /// Whether the screen is locked now. An error means that the desktop doesn't say so.
    fn is_locked(&self) -> Result<bool, String>;
}

pub trait Speaker {
    /// Plays this after what it already has. It is told as [`Sound::Played`] when its turn comes.
    fn play(&mut self, sound: Vec<f32>);
}

pub trait Microphone {}

pub struct PipeWire;

const LATENCY: &str = "20ms";

impl Devices for PipeWire {
    fn speaker(&self, hear: Hear) -> Result<Box<dyn Speaker>, String> {
        let mut speaker = start("--playback", &[])?;
        let mut input = speaker.stdin.take().expect("it is a pipe");
        let mut errors = speaker.stderr.take().expect("it is a pipe");
        // `pw-cat` takes 4 KB at a time. Two of those wait for it, 43 ms, and no more, or the voice would go on after it
        // was stopped.
        // SAFETY: the descriptor is open, and this only changes the size of its buffer.
        unsafe { libc::fcntl(input.as_raw_fd(), libc::F_SETPIPE_SZ, 8192) };
        let (send, frames) = channel::<Vec<f32>>();
        thread::spawn(move || {
            loop {
                let (sound, asked) = match frames.try_recv() {
                    Ok(sound) => (sound, true),
                    Err(TryRecvError::Empty) => (vec![0.0; SPOKEN_FRAME], false),
                    Err(TryRecvError::Disconnected) => return,
                };
                let bytes: Vec<u8> = sound.iter().flat_map(|sample| sample.to_le_bytes()).collect();
                // This waits until there is room, so the speaker itself sets the pace.
                let told = if input.write_all(&bytes).is_ok() {
                    Sound::Played { sound, asked }
                } else {
                    Sound::Failed(format!("The speaker stopped. {}", rest(&mut errors)))
                };
                let failed = matches!(told, Sound::Failed(_));
                if !hear(told) || failed {
                    return;
                }
            }
        });
        Ok(Box::new(Open { program: speaker, send }))
    }

    fn microphone(&self, hear: Hear) -> Result<Box<dyn Microphone>, String> {
        // Left to itself, PipeWire would record what the speaker plays when there is no microphone, and go on with that
        // when a headset is taken off.
        let target = input()?;
        let stay = "{ node.dont-reconnect = true node.dont-fallback = true node.dont-move = true }";
        let mut microphone = start("--record", &["--target", &target, "--properties", stay])?;
        let mut output = microphone.stdout.take().expect("it is a pipe");
        let mut errors = microphone.stderr.take().expect("it is a pipe");
        thread::spawn(move || {
            let mut bytes = [0; SPOKEN_FRAME * 4];
            while output.read_exact(&mut bytes).is_ok() {
                let (samples, _) = bytes.as_chunks::<4>();
                if !hear(Sound::Heard(samples.iter().map(|four| f32::from_le_bytes(*four)).collect())) {
                    return;
                }
            }
            hear(Sound::Failed(format!("The microphone is gone, so nothing is heard any more. {}", rest(&mut errors))));
        });
        Ok(Box::new(Open { program: microphone, send: channel().0 }))
    }

    fn watch_lock(&self, locked: Box<dyn Fn() + Send + Sync>) -> Result<(), String> {
        let locked: Arc<dyn Fn() + Send + Sync> = locked.into();
        crate::lock::watch(move || locked())
    }

    fn is_locked(&self) -> Result<bool, String> {
        crate::lock::is_locked()
    }
}

/// The name of the microphone that the user picked in the system.
fn input() -> Result<String, String> {
    let dump = Command::new("pw-dump").output().map_err(|why| format!("{MISSING}: {why}"))?;
    let all: Value = serde_json::from_slice(&dump.stdout)
        .map_err(|_| format!("PipeWire doesn't answer. {}", String::from_utf8_lossy(&dump.stderr).trim()))?;
    real_input(&all).ok_or_else(|| "There is no microphone. Plug one in, or pick one in the sound settings.".into())
}

/// Only what really records counts. The sound of the speaker can be the default too.
fn real_input(dump: &Value) -> Option<String> {
    let all = dump.as_array()?;
    let default = all
        .iter()
        .filter(|one| one["props"]["metadata.name"] == "default")
        .flat_map(|one| one["metadata"].as_array().into_iter().flatten())
        .find(|entry| entry["key"] == "default.audio.source")?["value"]["name"]
        .as_str()?;
    let is_real = |one: &&Value| {
        let properties = &one["info"]["props"];
        let class = properties["media.class"].as_str().unwrap_or_default();
        properties["node.name"] == default && (class.starts_with("Audio/Source") || class == "Audio/Duplex")
    };
    all.iter().find(is_real).map(|_| default.to_owned())
}

fn rest(errors: &mut impl Read) -> String {
    let mut why = String::new();
    errors.read_to_string(&mut why).ok();
    why.trim().to_owned()
}

/// One `pw-cat`. It ends with this.
struct Open {
    program: Child,
    send: Sender<Vec<f32>>,
}

impl Speaker for Open {
    fn play(&mut self, sound: Vec<f32>) {
        // If the speaker has stopped, that is told as a sound.
        self.send.send(sound).ok();
    }
}

impl Microphone for Open {}

impl Drop for Open {
    fn drop(&mut self) {
        self.program.kill().ok();
        self.program.wait().ok();
    }
}

const MISSING: &str = "Voice needs PipeWire's program pw-cat for the microphone and the speaker (the package is called \
     pipewire-utils or pipewire-bin)";

/// Newer versions want to be told that there is no file format, and older ones don't know the word.
fn needs_raw() -> Result<bool, String> {
    static KNOWN: OnceLock<bool> = OnceLock::new();
    if let Some(known) = KNOWN.get() {
        return Ok(*known);
    }
    let help = Command::new("pw-cat").arg("--help").output().map_err(|why| format!("{MISSING}: {why}"))?;
    let raw = [help.stdout, help.stderr].iter().any(|text| String::from_utf8_lossy(text).contains("--raw"));
    Ok(*KNOWN.get_or_init(|| raw))
}

fn start(direction: &str, more: &[&str]) -> Result<Child, String> {
    let mut command = Command::new("pw-cat");
    command.args([direction, "--rate", &SPEAKS.to_string(), "--channels", "1", "--format", "f32"]);
    command.args(["--latency", LATENCY, "--media-role", "Communication"]).args(more);
    if needs_raw()? {
        command.arg("--raw");
    }
    command.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.spawn().map_err(|why| format!("{MISSING}: {why}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_sound_of_the_speaker_is_no_microphone() {
        let dump = |default: &str| {
            let node = |name: &str, class: &str| json!({"info": {"props": {"node.name": name, "media.class": class}}});
            let chosen = json!([{"key": "default.audio.source", "value": {"name": default}}]);
            json!([
                node("speaker", "Audio/Sink"),
                node("headset", "Audio/Source"),
                node("both", "Audio/Duplex"),
                {"props": {"metadata.name": "default"}, "metadata": chosen},
            ])
        };
        assert_eq!(real_input(&dump("headset")).as_deref(), Some("headset"));
        assert_eq!(real_input(&dump("both")).as_deref(), Some("both"));
        assert_eq!(real_input(&dump("speaker")), None);
        assert_eq!(real_input(&dump("speaker.monitor")), None);
        assert_eq!(real_input(&dump("gone")), None);
        assert_eq!(real_input(&json!([])), None);
    }
}
