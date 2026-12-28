//! The microphone and the speaker, through PipeWire's own program `pw-cat`. It is there on every desktop with PipeWire,
//! follows the devices that the user picks in the system, and needs nothing at build time.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::talk::{FRAMES, HEARD_FRAME, HEARS, SPEAKS};

/// What the microphone sends: 10 ms of sound, or why there is no more.
pub type Heard = Box<dyn Fn(Result<Vec<f32>, String>) -> bool + Send>;

pub trait Devices {
    /// Opens the speaker, and the microphone when `listen` is set. Without it `heard` gets silence in the same rhythm. It
    /// says whether anybody still listens.
    fn open(&self, listen: bool, heard: Heard) -> Result<Box<dyn Speaker>, String>;
    /// How long it takes until something played can be heard, in frames.
    fn delay(&self) -> usize;
}

/// Closing it closes the microphone too.
pub trait Speaker {
    /// Takes 10 ms, unless it still has enough. Then the same has to be offered again.
    fn play(&mut self, sound: &[f32]) -> Result<bool, String>;
}

pub struct PipeWire;

const LATENCY: &str = "20ms";

impl Devices for PipeWire {
    fn open(&self, listen: bool, heard: Heard) -> Result<Box<dyn Speaker>, String> {
        let raw = needs_raw()?;
        let mut speaker = start("--playback", SPEAKS, raw)?;
        let mut input = speaker.stdin.take().expect("it is a pipe");
        // As little as possible waits in the pipe, or the voice would go on after it was stopped.
        // SAFETY: the descriptor is open, and this only changes the size of its buffer.
        unsafe { libc::fcntl(input.as_raw_fd(), libc::F_SETPIPE_SZ, 4096) };
        let (send, frames) = sync_channel::<Vec<u8>>(1);
        thread::spawn(move || {
            for frame in frames {
                if input.write_all(&frame).is_err() {
                    return;
                }
            }
        });
        let microphone = if listen {
            let mut microphone = start("--record", HEARS, raw)?;
            let mut output = microphone.stdout.take().expect("it is a pipe");
            let mut errors = microphone.stderr.take().expect("it is a pipe");
            thread::spawn(move || {
                let mut bytes = [0; HEARD_FRAME * 4];
                while output.read_exact(&mut bytes).is_ok() {
                    let (samples, _) = bytes.as_chunks::<4>();
                    if !heard(Ok(samples.iter().map(|four| f32::from_le_bytes(*four)).collect())) {
                        return;
                    }
                }
                let mut why = String::new();
                errors.read_to_string(&mut why).ok();
                heard(Err(format!("The microphone stopped. {}", why.trim())));
            });
            Some(microphone)
        } else {
            thread::spawn(move || {
                let mut next = Instant::now();
                while heard(Ok(vec![0.0; HEARD_FRAME])) {
                    next += Duration::from_secs(1) / FRAMES as u32;
                    thread::sleep(next.saturating_duration_since(Instant::now()));
                }
            });
            None
        };
        Ok(Box::new(Open { speaker, microphone, send }))
    }

    fn delay(&self) -> usize {
        // The pipe, the channel, and PipeWire's own 20 ms.
        7
    }
}

struct Open {
    speaker: Child,
    microphone: Option<Child>,
    send: SyncSender<Vec<u8>>,
}

impl Speaker for Open {
    fn play(&mut self, sound: &[f32]) -> Result<bool, String> {
        match self.send.try_send(sound.iter().flat_map(|sample| sample.to_le_bytes()).collect()) {
            Ok(()) => Ok(true),
            Err(TrySendError::Full(_)) => Ok(false),
            Err(TrySendError::Disconnected(_)) => {
                let mut why = String::new();
                if let Some(mut errors) = self.speaker.stderr.take() {
                    errors.read_to_string(&mut why).ok();
                }
                Err(format!("The speaker stopped. {}", why.trim()))
            }
        }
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

fn start(direction: &str, rate: usize, raw: bool) -> Result<Child, String> {
    let mut command = Command::new("pw-cat");
    command.args([direction, "--rate", &rate.to_string(), "--channels", "1", "--format", "f32"]);
    command.args(["--latency", LATENCY, "--media-role", "Communication"]);
    if raw {
        command.arg("--raw");
    }
    command.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.spawn().map_err(|why| format!("{MISSING}: {why}"))
}
