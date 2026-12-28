//! The microphone and the speaker, through PipeWire's own program `pw-cat`. It is there on every desktop with PipeWire,
//! follows the devices that the user picks in the system, and needs nothing at build time.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread;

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
    /// Opens the speaker, and the microphone when `listen` is set. `hear` is called from other threads.
    fn open(&self, listen: bool, hear: Hear) -> Result<Box<dyn Speaker>, String>;
}

/// Closing it closes the microphone too.
pub trait Speaker {
    /// Plays this after what it already has. It is told as [`Sound::Played`] when its turn comes.
    fn play(&mut self, sound: Vec<f32>);
}

pub struct PipeWire;

const LATENCY: &str = "20ms";

impl Devices for PipeWire {
    fn open(&self, listen: bool, hear: Hear) -> Result<Box<dyn Speaker>, String> {
        let raw = needs_raw()?;
        let hear = Arc::new(Mutex::new(hear));
        let mut speaker = start("--playback", raw)?;
        let mut input = speaker.stdin.take().expect("it is a pipe");
        let mut errors = speaker.stderr.take().expect("it is a pipe");
        // `pw-cat` takes 4 KB at a time. Two of those wait for it, 43 ms, and no more, or the voice would go on after it
        // was stopped.
        // SAFETY: the descriptor is open, and this only changes the size of its buffer.
        unsafe { libc::fcntl(input.as_raw_fd(), libc::F_SETPIPE_SZ, 8192) };
        let (send, frames) = channel::<Vec<f32>>();
        let tell = hear.clone();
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
                if !tell.lock().expect("nobody panics with it")(told) || failed {
                    return;
                }
            }
        });
        let microphone = if listen { Some(record(raw, hear)?) } else { None };
        Ok(Box::new(Open { speaker, microphone, send }))
    }
}

fn record(raw: bool, hear: Arc<Mutex<Hear>>) -> Result<Child, String> {
    let mut microphone = start("--record", raw)?;
    let mut output = microphone.stdout.take().expect("it is a pipe");
    let mut errors = microphone.stderr.take().expect("it is a pipe");
    thread::spawn(move || {
        let mut bytes = [0; SPOKEN_FRAME * 4];
        while output.read_exact(&mut bytes).is_ok() {
            let (samples, _) = bytes.as_chunks::<4>();
            let sound = samples.iter().map(|four| f32::from_le_bytes(*four)).collect();
            if !hear.lock().expect("nobody panics with it")(Sound::Heard(sound)) {
                return;
            }
        }
        let failed = Sound::Failed(format!("The microphone stopped. {}", rest(&mut errors)));
        hear.lock().expect("nobody panics with it")(failed);
    });
    Ok(microphone)
}

fn rest(errors: &mut impl Read) -> String {
    let mut why = String::new();
    errors.read_to_string(&mut why).ok();
    why.trim().to_owned()
}

struct Open {
    speaker: Child,
    microphone: Option<Child>,
    send: Sender<Vec<f32>>,
}

impl Speaker for Open {
    fn play(&mut self, sound: Vec<f32>) {
        // If the speaker has stopped, that is told as a sound.
        self.send.send(sound).ok();
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        for child in [Some(&mut self.speaker), self.microphone.as_mut()].into_iter().flatten() {
            child.kill().ok();
            child.wait().ok();
        }
    }
}

const MISSING: &str = "Voice needs PipeWire's program pw-cat for the microphone and the speaker (the package is called \
     pipewire-utils or pipewire-bin)";

/// Newer versions want to be told that there is no file format, and older ones don't know the word.
fn needs_raw() -> Result<bool, String> {
    let help = Command::new("pw-cat").arg("--help").output().map_err(|why| format!("{MISSING}: {why}"))?;
    Ok([help.stdout, help.stderr].iter().any(|text| String::from_utf8_lossy(text).contains("--raw")))
}

fn start(direction: &str, raw: bool) -> Result<Child, String> {
    let mut command = Command::new("pw-cat");
    command.args([direction, "--rate", &SPEAKS.to_string(), "--channels", "1", "--format", "f32"]);
    command.args(["--latency", LATENCY, "--media-role", "Communication"]);
    if raw {
        command.arg("--raw");
    }
    command.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.spawn().map_err(|why| format!("{MISSING}: {why}"))
}
