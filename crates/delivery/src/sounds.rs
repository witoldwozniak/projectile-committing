//! The five sounds, made here from sine waves, and the program that plays them.

use std::f64::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

use types::Sound;

use crate::harness;

/// The most pressing first: when several come at once, that one is played for all.
pub const ALL: [Sound; 5] = [Sound::Failure, Sound::Question, Sound::Merge, Sound::Finished, Sound::Message];

const RATE: u32 = 44_100;
/// How loud the loudest moment is, of 1.
const LOUD: f64 = 0.16;
/// Seconds from silence to the full tone, so that it doesn't click.
const ATTACK: f64 = 0.006;

/// A tone of a small bell.
struct Tone {
    /// Seconds from the beginning.
    at: f64,
    hertz: f64,
    /// Seconds until it is gone.
    lasts: f64,
}

fn tones(sound: Sound) -> Vec<Tone> {
    let tone = |at, hertz, lasts| Tone { at, hertz, lasts };
    match sound {
        // Up a chord, as something that came together.
        Sound::Merge => vec![tone(0.0, 523.25, 0.22), tone(0.08, 659.26, 0.22), tone(0.16, 783.99, 0.34)],
        // Up an octave and left open.
        Sound::Question => vec![tone(0.0, 440.0, 0.16), tone(0.12, 880.0, 0.28)],
        // Low, and down.
        Sound::Failure => vec![tone(0.0, 311.13, 0.2), tone(0.15, 233.08, 0.35)],
        // Two at once, as a full stop.
        Sound::Finished => vec![tone(0.0, 392.0, 0.4), tone(0.0, 587.33, 0.4)],
        // One light touch.
        Sound::Message => vec![tone(0.0, 1046.5, 0.14)],
    }
}

/// From -1 to 1.
fn samples(sound: Sound) -> Vec<f64> {
    let tones = tones(sound);
    let ends = tones.iter().map(|tone| tone.at + tone.lasts).fold(0.0, f64::max);
    let count = (ends * f64::from(RATE)) as u32;
    let at = |tone: &Tone, time: f64| {
        let time = time - tone.at;
        if !(0.0..tone.lasts).contains(&time) {
            return 0.0;
        }
        let rises = (time / ATTACK).min(1.0);
        // Nearly gone at its end, and then all of it.
        let fades = (-5.0 * time / tone.lasts).exp() * (1.0 - time / tone.lasts);
        let wave = |times: f64| (TAU * tone.hertz * times * time).sin();
        rises * fades * (wave(1.0) + 0.25 * wave(2.0) + 0.08 * wave(3.0))
    };
    let raw: Vec<f64> = (0..count)
        .map(|sample| f64::from(sample) / f64::from(RATE))
        .map(|time| tones.iter().map(|tone| at(tone, time)).sum())
        .collect();
    let loudest = raw.iter().fold(0.0_f64, |loudest, sample| loudest.max(sample.abs()));
    raw.into_iter().map(|sample| sample / loudest * LOUD).collect()
}

/// As a WAV file: one channel of 16 bits.
fn wav(sound: Sound) -> Vec<u8> {
    let samples = samples(sound);
    let size = u32::try_from(samples.len() * 2).expect("less than a second");
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + size).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2_u16.to_le_bytes());
    wav.extend(16_u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(size.to_le_bytes());
    wav.extend(samples.iter().flat_map(|sample| ((sample * f64::from(i16::MAX)) as i16).to_le_bytes()));
    wav
}

fn name(sound: Sound) -> &'static str {
    match sound {
        Sound::Merge => "merge",
        Sound::Question => "question",
        Sound::Failure => "failure",
        Sound::Finished => "finished",
        Sound::Message => "message",
    }
}

pub trait Speaker {
    fn play(&mut self, sound: Sound);
}

/// Plays through one of the players that come with the sound system.
pub struct Player {
    folder: PathBuf,
    tell: Arc<dyn Fn(Option<String>) + Send + Sync>,
}

/// With what each has to be started, the first that is installed is taken: PipeWire's, PulseAudio's and ALSA's own.
const PLAYERS: [(&str, &[&str]); 3] = [("pw-play", &[]), ("paplay", &[]), ("aplay", &["-q"])];

impl Player {
    /// The files go into `folder`, each when it is played the first time. `tell` gets what goes wrong.
    pub fn new(folder: &Path, tell: impl Fn(Option<String>) + Send + Sync + 'static) -> Player {
        Player { folder: folder.to_owned(), tell: Arc::new(tell) }
    }

    /// Plays it and waits until it is over.
    pub fn play_whole(&self, sound: Sound) -> Result<(), String> {
        play(&file(&self.folder, sound)?)
    }
}

impl Speaker for Player {
    fn play(&mut self, sound: Sound) {
        let (folder, tell) = (self.folder.clone(), self.tell.clone());
        thread::spawn(move || tell(file(&folder, sound).and_then(|file| play(&file)).err()));
    }
}

/// The file with this sound. It is written unless it is there already, as it should be.
fn file(folder: &Path, sound: Sound) -> Result<PathBuf, String> {
    let file = folder.join(name(sound)).with_extension("wav");
    let wav = wav(sound);
    if fs::read(&file).is_ok_and(|there| there == wav) {
        return Ok(file);
    }
    let new = file.with_extension("new");
    let written = fs::create_dir_all(folder).and_then(|()| fs::write(&new, wav)).and_then(|()| fs::rename(&new, &file));
    written.map_err(|problem| format!("A sound can't be written to {}: {problem}", file.display()))?;
    Ok(file)
}

fn play(file: &Path) -> Result<(), String> {
    for (player, args) in PLAYERS {
        let output =
            Command::new(player).args(args).arg(file).env_remove(harness::PASSWORD).stdin(Stdio::null()).output();
        return match output {
            Ok(output) if output.status.success() => Ok(()),
            Ok(output) => {
                let why = String::from_utf8_lossy(&output.stderr);
                Err(format!("`{player}` couldn't play a sound: {}", why.trim()))
            }
            Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => continue,
            Err(problem) => Err(format!("`{player}` doesn't start: {problem}")),
        };
    }
    Err("There are no sounds, because none of `pw-play`, `paplay` and `aplay` is installed.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sound_is_short_and_quiet_and_does_not_click() {
        for sound in ALL {
            let samples = samples(sound);
            let seconds = samples.len() as f64 / f64::from(RATE);
            assert!((0.1..=0.55).contains(&seconds), "{sound:?} takes {seconds} s");
            let loudest = samples.iter().fold(0.0_f64, |loudest, sample| loudest.max(sample.abs()));
            assert!((loudest - LOUD).abs() < 1e-9, "{sound:?} is as loud as {loudest}");
            let step = samples.windows(2).map(|two| (two[1] - two[0]).abs()).fold(0.0, f64::max);
            assert!(step < 0.05, "{sound:?} jumps by {step}");
            assert!(samples[0].abs() < 0.001 && samples.last().unwrap().abs() < 0.001, "{sound:?} is cut off");
        }
    }

    /// How strong a tone is in a sound.
    fn strength(samples: &[f64], hertz: f64) -> f64 {
        let turn = |sample: usize| TAU * hertz * sample as f64 / f64::from(RATE);
        let sum =
            |wave: fn(f64) -> f64| samples.iter().enumerate().map(|(at, value)| value * wave(turn(at))).sum::<f64>();
        sum(f64::sin).hypot(sum(f64::cos))
    }

    /// The strongest tone, in half tones.
    fn pitch(samples: &[f64]) -> i32 {
        let hertz = |half_tones: i32| 110.0 * (f64::from(half_tones) / 12.0).exp2();
        let by = |a: &i32, b: &i32| strength(samples, hertz(*a)).total_cmp(&strength(samples, hertz(*b)));
        (0..48).max_by(by).unwrap()
    }

    #[test]
    fn no_two_sounds_are_alike() {
        // What the ear tells them apart by: how they begin, how they end and how long they take.
        let marks = ALL.map(|sound| {
            let samples = samples(sound);
            let (begin, end) = samples.split_at(samples.len() / 3);
            (pitch(begin), pitch(end), samples.len() * 10 / RATE as usize)
        });
        for (at, a) in marks.iter().enumerate() {
            for (other, b) in marks.iter().enumerate().skip(at + 1) {
                let near = (a.0 - b.0).abs() < 3 && (a.1 - b.1).abs() < 3;
                assert!(!near, "{:?} and {:?} are alike: {a:?}, {b:?}", ALL[at], ALL[other]);
            }
        }
    }

    #[test]
    fn a_file_is_written_when_it_is_not_there_as_it_should_be() {
        let folder = crate::files::tests::nowhere();
        // Something is in the way of the folder, as when the disk is full.
        let sounds = folder.join("sounds");
        fs::write(&sounds, "").unwrap();
        let why = file(&sounds, Sound::Merge).unwrap_err();
        assert!(why.contains("can't be written"), "{why}");
        let (tell, told) = std::sync::mpsc::channel();
        Player::new(&sounds, move |why| drop(tell.send(why))).play(Sound::Merge);
        assert_eq!(told.recv().unwrap(), Some(why));
        fs::remove_file(&sounds).unwrap();
        let there = file(&sounds, Sound::Merge).unwrap();
        fs::write(&there, "half").unwrap();
        assert_eq!(fs::read(file(&sounds, Sound::Merge).unwrap()).unwrap(), wav(Sound::Merge));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_says_how_long_it_is() {
        let wav = wav(Sound::Message);
        assert_eq!((&wav[..4], &wav[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, wav.len() - 44);
    }
}
