//! The whole program with its real models in a room that is made up: the user is a recording made with one of the voices,
//! and what the speaker plays comes back into the microphone, later and changed, as in a real room.
//!
//! ```sh
//! cargo test -p voice --features models --release --test conversation -- --test-threads 2
//! ```
//!
//! With `VOICE_HEX` naming the `local-api.json` of a real Hex that one writes down what is said, otherwise a stand-in.
#![cfg(all(feature = "models", not(target_arch = "wasm32")))]

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use voice::device::{Devices, Hear, Microphone, Sound, Speaker};
use voice::ears::{Detector, Runtime};
use voice::echo::Echo;
use voice::hex::Hex;
use voice::policy::Policy;
use voice::program::{Event, Places, look_back, run};
use voice::store::{Catalog, Speaks, Store};
use voice::talk::{Do, Frame, HEARS, SPEAKS, SPOKEN_FRAME, Talk};
use voice::voices::Voice;
use voice_wire::{Ask, Choices, State, Tell};

fn store() -> Store {
    let usual = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/voices");
    let store = Store { root: std::env::var_os("PROJECTILE_VOICES").map_or(usual, PathBuf::from) };
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        for what in ["listening", "phonon", "supertonic-f", "supertonic-m"] {
            store
                .install(
                    &Catalog::read(),
                    &Catalog::read().pack(what).unwrap(),
                    &AtomicBool::new(false),
                    &mut |_, _| {},
                )
                .unwrap();
        }
    });
    store
}

/// A person who says this, at the rate of the microphone, with silence at neither end.
fn person(text: &str, language: &str) -> Vec<f32> {
    static VOICES: Mutex<Vec<(String, Voice)>> = Mutex::new(Vec::new());
    let store = store();
    let mut voices = VOICES.lock().unwrap();
    if voices.iter().all(|(known, _)| known != language) {
        let catalog = Catalog::read();
        let runtime = Runtime::open(&store.path(catalog.program("onnxruntime"))).unwrap();
        let mut entry = catalog.voice("supertonic-m").unwrap().clone();
        entry.language = language.into();
        let Speaks::Supertonic { language: spoken, .. } = &mut entry.speaks else { panic!("it is another model") };
        *spoken = language.into();
        voices.push((language.into(), Voice::load(&entry, &catalog, &store, Some(&runtime)).unwrap()));
    }
    let (_, voice) = voices.iter_mut().find(|(known, _)| known == language).unwrap();
    let mut sound = Vec::new();
    voice
        .speak(text, &mut |piece| {
            sound.extend_from_slice(piece);
            true
        })
        .unwrap();
    let sound = slower(&sound);
    let loud = |sample: &f32| sample.abs() > 0.02;
    sound[sound.iter().position(loud).unwrap()..=sound.iter().rposition(loud).unwrap()].to_vec()
}

fn slower(sound: &[f32]) -> Vec<f32> {
    sound.as_chunks::<3>().0.iter().map(|three| three.iter().sum::<f32>() / 3.0).collect()
}

/// The sentence with a pause to think, at the quietest place in its second half.
fn thinks(sound: &[f32], pause: f32) -> Vec<f32> {
    let loudness = |at: usize| sound[at..at + 800].iter().map(|sample| sample * sample).sum::<f32>();
    let middle = (sound.len() * 60 / 100..sound.len() * 80 / 100).step_by(80);
    let at = middle.min_by(|a, b| loudness(*a).total_cmp(&loudness(*b))).unwrap() + 400;
    let mut out = sound[..at].to_vec();
    out.extend(vec![0.0; (pause * HEARS as f32) as usize]);
    out.extend(&sound[at..]);
    out
}

/// The made-up room.
#[derive(Clone, Default)]
struct Room {
    inside: Arc<Mutex<Inside>>,
}

#[derive(Default)]
struct Inside {
    /// What the user will say.
    says: VecDeque<f32>,
    /// What the speaker still has to play, and all that it has played.
    waits: VecDeque<Vec<f32>>,
    played: Vec<f32>,
    /// Who hears what the devices do, while they are open.
    speaker: Option<Arc<Mutex<Hear>>>,
    microphone: Option<Arc<Mutex<Hear>>>,
    runs: bool,
    /// There is no microphone any more.
    unplugged: bool,
    locked: Option<Box<dyn Fn() + Send + Sync>>,
}

/// How loud the speaker comes back, after how many seconds.
const WALLS: [(f32, f32); 5] = [(0.060, 0.35), (0.067, -0.18), (0.079, 0.12), (0.096, -0.07), (0.130, 0.04)];

/// What comes back into the microphone at this sample of what is played.
fn echo(played: &[f32], at: usize) -> f32 {
    let from = |(late, loud): (f32, f32)| {
        let back = (late * SPEAKS as f32) as usize;
        // A small speaker distorts what is loud.
        at.checked_sub(back).map_or(0.0, |at| (played[at] * 1.5).tanh() / 1.5 * loud)
    };
    WALLS.into_iter().map(from).sum()
}

/// The noise of the room and of the microphone.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 as f32 / u32::MAX as f32 - 0.5) * 0.002
    }
}

impl Room {
    fn say(&self, sound: &[f32]) {
        self.inside.lock().unwrap().says.extend(sound);
    }

    fn played(&self) -> Vec<f32> {
        self.inside.lock().unwrap().played.clone()
    }
}

impl Room {
    /// Both devices work in the same rhythm, and each only while it is open.
    fn begin(&self) {
        let room = self.inside.clone();
        thread::spawn(move || {
            let (mut next, mut noise, mut said) = (Instant::now(), Noise(1), 0.0);
            loop {
                let (heard, played) = {
                    let mut room = room.lock().unwrap();
                    if room.speaker.is_none() && room.microphone.is_none() {
                        room.runs = false;
                        return;
                    }
                    let next = if room.speaker.is_some() { room.waits.pop_front() } else { None };
                    let asked = next.is_some();
                    let playing = next.unwrap_or(vec![0.0; SPOKEN_FRAME]);
                    room.played.extend(&playing);
                    let before = room.played.len() - SPOKEN_FRAME;
                    let mut heard = Vec::new();
                    for at in 0..SPOKEN_FRAME {
                        // The recording has a third of the rate.
                        if at % 3 == 0 {
                            said = room.says.pop_front().unwrap_or(0.0);
                        }
                        let sample = said + noise.next() + echo(&room.played, before + at);
                        heard.push(sample.clamp(-1.0, 1.0));
                    }
                    let microphone = room.microphone.clone().map(|hear| (hear, Sound::Heard(heard)));
                    let speaker = room.speaker.clone().map(|hear| (hear, Sound::Played { sound: playing, asked }));
                    (microphone, speaker)
                };
                for (hear, sound) in [played, heard].into_iter().flatten() {
                    hear.lock().unwrap()(sound);
                }
                next += Duration::from_millis(10);
                thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
    }

    /// Whether the speaker and the microphone are open.
    fn open(&self) -> (bool, bool) {
        let room = self.inside.lock().unwrap();
        (room.speaker.is_some(), room.microphone.is_some())
    }

    fn set(&self, change: impl FnOnce(&mut Inside)) {
        let mut room = self.inside.lock().unwrap();
        change(&mut room);
        if !std::mem::replace(&mut room.runs, true) {
            drop(room);
            self.begin();
        }
    }
}

impl Devices for Room {
    fn speaker(&self, hear: Hear) -> Result<Box<dyn Speaker>, String> {
        self.set(|room| room.speaker = Some(Arc::new(Mutex::new(hear))));
        Ok(Box::new(Open { room: self.inside.clone(), speaker: true }))
    }

    fn microphone(&self, hear: Hear) -> Result<Box<dyn Microphone>, String> {
        if self.inside.lock().unwrap().unplugged {
            return Err("There is no microphone".into());
        }
        self.set(|room| room.microphone = Some(Arc::new(Mutex::new(hear))));
        Ok(Box::new(Open { room: self.inside.clone(), speaker: false }))
    }

    fn watch_lock(&self, locked: Box<dyn Fn() + Send + Sync>) -> Result<(), String> {
        self.inside.lock().unwrap().locked = Some(locked);
        Ok(())
    }

    fn is_locked(&self) -> Result<bool, String> {
        Ok(false)
    }
}

struct Open {
    room: Arc<Mutex<Inside>>,
    speaker: bool,
}

impl Speaker for Open {
    fn play(&mut self, sound: Vec<f32>) {
        self.room.lock().unwrap().waits.push_back(sound);
    }
}

impl Microphone for Open {}

impl Drop for Open {
    fn drop(&mut self) {
        let mut room = self.room.lock().unwrap();
        if self.speaker {
            room.speaker = None;
            room.waits.clear();
        } else {
            room.microphone = None;
        }
    }
}

struct Talking {
    room: Room,
    asks: Sender<Event>,
    tells: Receiver<(Instant, Tell)>,
    told: Vec<(Instant, Tell)>,
}

impl Drop for Talking {
    fn drop(&mut self) {
        // Otherwise it goes on listening beside the next test.
        self.asks.send(Event::End).ok();
    }
}

fn talking(choices: &str) -> Talking {
    static COUNT: Mutex<u32> = Mutex::new(0);
    let number = {
        let mut count = COUNT.lock().unwrap();
        *count += 1;
        *count
    };
    let folder = std::env::temp_dir().join(format!("voice-test-{}-{number}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let kept = folder.join("voice.json");
    std::fs::write(&kept, choices).unwrap();
    let places = Places { models: store().root, choices: kept, hex: hex(&folder) };
    let room = Room::default();
    let (asks, events) = channel();
    let (send, tells) = channel();
    let (devices, back) = (room.clone(), asks.clone());
    thread::spawn(move || {
        run(places, &devices, back, events, &mut |tell| {
            send.send((Instant::now(), tell)).ok();
        })
        .unwrap();
    });
    let mut talking = Talking { room, asks, tells, told: Vec::new() };
    talking.ask(Ask::Listen { to: "1 here".into(), pressed: true, name: "Lamps".into(), take: false });
    talking.until("it listens", 20.0, |tell| *tell == Tell::State { state: State::Listening });
    talking
}

/// Whether or not talking interrupts it already.
fn speaks(tell: &Tell) -> bool {
    matches!(tell, Tell::State { state: State::Speaking | State::OnlySpeaking })
}

/// What the stand-in understands. The tests that change it are the only ones that look at it.
static STANDS_IN: Mutex<&str> = Mutex::new("understood");

/// The real one, or one that has always understood the same.
fn hex(folder: &std::path::Path) -> PathBuf {
    if let Some(file) = std::env::var_os("VOICE_HEX") {
        return file.into();
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let file = folder.join("local-api.json");
    let port = listener.local_addr().unwrap().port();
    std::fs::write(&file, format!(r#"{{"port":{port},"token":"t"}}"#)).unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (mut all, mut buffer) = (Vec::new(), [0; 1 << 16]);
            let (head, length) = loop {
                let count = stream.read(&mut buffer).unwrap();
                all.extend(&buffer[..count]);
                if let Some(end) = all.windows(4).position(|four| four == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&all[..end]).to_lowercase();
                    let length = head
                        .split("content-length: ")
                        .nth(1)
                        .map_or(0, |rest| rest.split('\r').next().unwrap().parse::<usize>().unwrap());
                    break (head, end + 4 + length);
                }
            };
            while all.len() < length {
                let count = stream.read(&mut buffer).unwrap();
                all.extend(&buffer[..count]);
            }
            let body = if head.starts_with("get") {
                r#"[{"id":"x","installed":true,"verified":true,"languages":["en","pl"],"supportsLanguageDetection":true}]"#
            } else {
                &*format!(r#"{{"transcript":"{}"}}"#, STANDS_IN.lock().unwrap())
            };
            let length = body.len();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}").unwrap();
        }
    });
    file
}

impl Talking {
    fn ask(&self, ask: Ask) {
        self.asks.send(Event::Ask(ask)).unwrap();
    }

    fn answer(&self, id: &str, text: &str) {
        self.ask(Ask::Answer { answer: id.into(), part: 0, text: text.into() });
    }

    fn until(&mut self, what: &str, seconds: f32, is_it: impl Fn(&Tell) -> bool) -> (Instant, Tell) {
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let Ok(told) = self.tells.recv_timeout(left) else {
                panic!("{what}: nothing after {seconds} s, but {:?}", self.after_setup())
            };
            assert!(!matches!(told.1, Tell::Problem { .. }), "{told:?}");
            self.told.push(told.clone());
            if is_it(&told.1) {
                return told;
            }
        }
    }

    /// Lets time pass, and gives back what was told.
    fn wait(&mut self, seconds: f32) -> Vec<Tell> {
        thread::sleep(Duration::from_secs_f32(seconds));
        let new: Vec<_> = self.tells.try_iter().collect();
        self.told.extend(new.clone());
        new.into_iter().map(|(_, tell)| tell).collect()
    }

    fn after_setup(&self) -> Vec<&Tell> {
        self.told.iter().map(|(_, tell)| tell).filter(|tell| !matches!(tell, Tell::Setup { .. })).collect()
    }

    fn turn(&mut self, seconds: f32) -> (Instant, String, Option<String>) {
        let (when, tell) = self.until("a turn", seconds, |tell| matches!(tell, Tell::Turn { .. }));
        let Tell::Turn { text, heard, .. } = tell else { unreachable!("it was asked for") };
        println!("turn: {text:?}, heard: {heard:?}");
        (when, text.to_lowercase(), heard.map(|heard| heard.text))
    }
}

fn understands() -> Option<Hex> {
    std::env::var_os("VOICE_HEX").map(|file| Hex::new(file.into()))
}

/// Whether these words were understood, when there is a real Hex.
fn has(text: &str, words: &[&str]) {
    if understands().is_some() {
        for word in words {
            assert!(text.contains(word), "\"{word}\" isn't in \"{text}\"");
        }
    }
}

fn a_pause_and_then_the_end(language: &str, sentence: &str, words: &[&str]) {
    let whole = person(sentence, language);
    let mut talking = talking(&format!(r#"{{"choices":{{"language":"{language}"}}}}"#));
    let recording = thinks(&whole, 1.5);
    let ends = Instant::now() + Duration::from_secs_f32(recording.len() as f32 / HEARS as f32);
    talking.room.say(&recording);
    let (when, _) = talking.until("the end", 20.0, |tell| *tell == Tell::State { state: State::Thinking });
    assert!(when > ends, "it ended in the pause");
    let after = when.saturating_duration_since(ends).as_secs_f32();
    let (written, text, _) = talking.turn(20.0);
    let hex = written.saturating_duration_since(when).as_secs_f32();
    println!("{language}: it ended {after:.2} s after the last word, and Hex took {hex:.2} s");
    assert!(after < 1.2);
    has(&text, words);
    assert!(!talking.wait(1.0).iter().any(|tell| matches!(tell, Tell::Turn { .. })), "it was one turn");
}

#[test]
fn a_pause_to_think_is_not_the_end_in_english() {
    let sentence = "I would like you to run all the tests again before you open the pull request.";
    a_pause_and_then_the_end("en", sentence, &["run all the tests", "pull request"]);
}

#[test]
fn a_pause_to_think_is_not_the_end_in_polish() {
    let sentence = "Chciałbym, żebyś najpierw uruchomił wszystkie testy, a potem poprawił dokumentację.";
    a_pause_and_then_the_end("pl", sentence, &["uruchomił", "dokumentację"]);
}

const ANSWER: &str = "All of the tests pass now. The first one was too slow, because it waited for the disk each time. \
     I have changed it so that it keeps the file in memory. That makes the whole run about twice as fast as before. ";

#[test]
fn its_own_voice_in_the_microphone_starts_nothing() {
    for (language, answer) in [
        ("en", ANSWER),
        (
            "pl",
            "Wszystkie testy już przechodzą. Pierwszy był za wolny, bo za każdym razem czekał na dysk. Teraz trzyma \
             plik w pamięci, więc całość trwa o połowę krócej niż przedtem.",
        ),
    ] {
        let mut talking = talking("{}");
        talking.answer("a", answer);
        talking.ask(Ask::AnswerDone { answer: "a".into(), part: 0 });
        talking.until("it speaks", 15.0, speaks);
        talking.until("it has finished", 40.0, |tell| *tell == Tell::State { state: State::Listening });
        talking.wait(1.0);
        let wrong = |tell: &&Tell| {
            matches!(tell, Tell::Turn { .. } | Tell::Interrupted { .. } | Tell::State { state: State::Hearing })
        };
        assert_eq!(talking.after_setup().into_iter().find(wrong), None, "{language}");
    }
}

/// Its first sentences are the hardest, because the canceller doesn't know the room yet. This one needs no clock, so it
/// tries many of them.
#[test]
fn its_first_sentences_do_not_stop_themselves() {
    let store = store();
    let catalog = Catalog::read();
    let runtime = Runtime::open(&store.path(catalog.program("onnxruntime"))).unwrap();
    let says = [
        (
            "en",
            "phonon",
            [
                "All of the tests pass now.",
                "The first one was too slow.",
                "I found it.",
                "Shall I open a pull request?",
                "Hello, I can hear you.",
                "Yes, that works.",
            ],
        ),
        (
            "pl",
            "supertonic-f",
            [
                "Wszystkie testy już przechodzą.",
                "Znalazłam błąd.",
                "Pierwszy był za wolny.",
                "Tak, to działa.",
                "Otworzyć pull requesta?",
                "Sprawdzam jeszcze raz.",
            ],
        ),
    ];
    let mut stopped = Vec::new();
    for (language, voice, sentences) in says {
        let mut voice = Voice::load(catalog.voice(voice).unwrap(), &catalog, &store, Some(&runtime)).unwrap();
        let sounds = sentences.map(|text| {
            let mut sound = Vec::new();
            let mut add = |piece: &[f32]| {
                sound.extend_from_slice(piece);
                true
            };
            voice.speak(text, &mut add).unwrap();
            sound
        });
        for first in 0..sentences.len() {
            // How long it was silent before.
            for lead in [5, 130, 200] {
                let choices = Choices { language: Some(language.into()), ..Choices::default() };
                let mut talk = Talk::new(Policy::read(), choices, 11);
                let mut echoes = Echo::new();
                let mut detector = Detector::load(&runtime, &store.path("silero-vad/model.onnx")).unwrap();
                let (mut played, mut noise) = (Vec::new(), Noise(1));
                talk.listen("1 here".into());
                for frame in 0.. {
                    if frame == lead {
                        for at in 0..4 {
                            talk.answer("a", 0, &format!("{} ", sentences[(first + at) % sentences.len()]));
                        }
                        talk.answer_done("a", 0);
                    }
                    let mut next = [0.0; SPOKEN_FRAME];
                    talk.play(&mut next);
                    let from = played.len();
                    played.extend(next);
                    let heard: Vec<f32> =
                        (from..played.len()).map(|at| (noise.next() + echo(&played, at)).clamp(-1.0, 1.0)).collect();
                    echoes.played(&next);
                    let clean = echoes.clean(&heard);
                    let speech = detector.hear(&clean).unwrap();
                    talk.frame(&Frame { sound: &clean, speech });
                    let mut over = false;
                    for one in talk.take() {
                        match one {
                            Do::Speak { line, text, .. } => {
                                let which = sentences.iter().position(|known| *known == text).unwrap();
                                talk.sound(line, &sounds[which]);
                                talk.spoken(line, Ok(()));
                            }
                            Do::Tell(Tell::State { state: State::Hearing }) => {
                                stopped.push((sentences[first], lead, frame));
                                over = true;
                            }
                            _ => {}
                        }
                    }
                    if over || (frame > lead && talk.is_silent()) {
                        break;
                    }
                }
            }
        }
    }
    assert!(stopped.is_empty(), "{} of 36 took their own voice for the user's: {stopped:?}", stopped.len());
}

#[test]
fn talking_over_the_answer_stops_it_at_once() {
    let words = person("Stop, please run only the first test.", "en");
    let mut talking = talking("{}");
    talking.answer("a", ANSWER);
    talking.until("it speaks", 10.0, |tell| *tell == Tell::State { state: State::Speaking });
    talking.wait(2.5);
    let begins = Instant::now();
    talking.room.say(&words);
    let (when, tell) = talking.until("it stops", 5.0, |tell| matches!(tell, Tell::Interrupted { .. }));
    let after = when.saturating_duration_since(begins).as_secs_f32();
    println!("stopped after {after:.2} s: {tell:?}");
    // Mostly 0.3 s. Now and then the first word drowns in the voice, and the second one stops it.
    assert!(after < 0.8);
    thread::sleep(Duration::from_millis(100));
    let silent = talking.room.played().len();
    let (_, text, heard) = talking.turn(10.0);
    let heard = heard.unwrap();
    assert!(
        ANSWER.starts_with(&heard) && heard.split(' ').count() > 5 && heard.len() < ANSWER.len() / 2 + 40,
        "{heard}"
    );
    has(&text, &["first test"]);
    assert!(talking.room.played()[silent..].iter().all(|sample| *sample == 0.0), "it was silent from then on");
    if let Some(hex) = understands() {
        // What was really heard from the speaker, against what the agent is told.
        let written = hex.write(&slower(&talking.room.played()), Some("en")).unwrap();
        println!("played: {written:?}");
        let count = |text: &str| text.split(' ').count() as i32;
        assert!((count(&written) - count(&heard)).abs() <= 2, "{written:?} and {heard:?}");
    }
}

/// What becomes of `words` that are said so many seconds after the voice began to speak: whether they have to be checked
/// before they are sent, and what was recorded. It needs no clock.
fn said_over(sentences: &[(&str, Vec<f32>)], words: &[f32], after: f32) -> (bool, Vec<f32>) {
    let store = store();
    let runtime = Runtime::open(&store.path(Catalog::read().program("onnxruntime"))).unwrap();
    let detector = || Detector::load(&runtime, &store.path("silero-vad/model.onnx")).unwrap();
    let policy = Policy::read();
    let mut talk = Talk::new(policy.clone(), Choices { language: Some("en".into()), ..Choices::default() }, 11);
    let (mut echoes, mut ears) = (Echo::new(), detector());
    let (mut played, mut noise, mut recorded) = (Vec::new(), Noise(1), Vec::new());
    let begins = ((0.5 + after) * SPEAKS as f32) as usize;
    talk.listen("1 here".into());
    for frame in 0..2000 {
        if frame == 50 {
            sentences.iter().for_each(|(text, _)| talk.answer("a", 0, &format!("{text} ")));
            talk.answer_done("a", 0);
        }
        let mut next = [0.0; SPOKEN_FRAME];
        talk.play(&mut next);
        let from = played.len();
        played.extend(next);
        let mut said =
            |at: usize| at.checked_sub(begins).and_then(|at| words.get(at / 3)).unwrap_or(&0.0) + noise.next();
        let heard: Vec<f32> = (from..played.len()).map(|at| (said(at) + echo(&played, at)).clamp(-1.0, 1.0)).collect();
        echoes.played(&next);
        let clean = echoes.clean(&heard);
        let speech = ears.hear(&clean).unwrap();
        talk.frame(&Frame { sound: &clean, speech });
        for one in talk.take() {
            match one {
                Do::Speak { line, text, .. } => {
                    if let Some((_, sound)) = sentences.iter().find(|(known, _)| *known == text) {
                        talk.sound(line, sound);
                    }
                    talk.spoken(line, Ok(()));
                }
                Do::LookBack { frames } => {
                    talk.looked_back(look_back(&echoes, &mut detector(), &policy, frames).unwrap());
                }
                Do::Judge { pause, .. } => talk.judged(pause, 1.0),
                Do::Write { turn, sound } => {
                    recorded = sound;
                    // They still talk after a pause, so this isn't all of it.
                    if frame * HEARS / 100 > begins / 3 + words.len() {
                        talk.written(turn, Ok("Understood.".into()));
                    }
                }
                Do::Tell(Tell::Turn { check, .. }) => return (check, recorded),
                _ => {}
            }
        }
    }
    panic!("nothing was understood of what was said after {after} s")
}

#[test]
fn what_may_have_begun_before_it_could_interrupt_is_never_sent_by_itself() {
    let store = store();
    let catalog = Catalog::read();
    let runtime = Runtime::open(&store.path(catalog.program("onnxruntime"))).unwrap();
    let mut voice = Voice::load(catalog.voice("phonon").unwrap(), &catalog, &store, Some(&runtime)).unwrap();
    let answer = [
        "All of the tests pass now.",
        "The first one was too slow, because it waited for the disk each time.",
        "I have changed it so that it keeps the file in memory.",
    ];
    let answer = answer.map(|text| {
        let mut sound = Vec::new();
        let mut add = |piece: &[f32]| {
            sound.extend_from_slice(piece);
            true
        };
        voice.speak(text, &mut add).unwrap();
        (text, sound)
    });
    let mut wrong = Vec::new();
    for (text, first) in [
        ("Do not delete the branch, only show me what is in it.", "do not delete"),
        ("Don't publish it yet, first run the tests again.", "don't publish"),
        ("No, never push to main without asking me.", "no"),
        ("Stop, that is the wrong file, open the other one.", "stop"),
        ("Wait, only the second test should be skipped.", "wait"),
        ("Never mind the warning, just show me the list.", "never mind"),
    ] {
        let words = person(text, "en");
        for (after, sent) in [
            (0.05, Some(false)),
            (0.3, Some(false)),
            (0.6, Some(false)),
            (0.9, Some(false)),
            (1.2, Some(false)),
            // Here it depends on how surely the recording shows it.
            (1.5, None),
            (1.8, None),
            (2.1, None),
            (2.5, None),
            (3.0, Some(true)),
            (4.0, Some(true)),
        ] {
            let (check, sound) = said_over(&answer, &words, after);
            let written = understands().map(|hex| hex.write(&sound, Some("en")).unwrap().to_lowercase());
            println!("{after} {}: {written:?}", if check { "to check" } else { "sent" });
            if sent.is_some_and(|sent| sent == check)
                || !check && written.is_some_and(|written| !written.contains(first))
            {
                wrong.push((text, after, check));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// They begin while it can't be interrupted yet, and what they say first turns the rest around.
#[test]
fn who_talks_right_after_the_voice_began_is_heard_from_the_first_word() {
    for (after, text, first) in [
        (0.1, "Do not delete the branch, only show me what is in it.", "do not delete the branch"),
        (0.4, "Don't publish it yet, first run the tests again.", "don't publish it yet"),
        (0.8, "Do not delete the branch, only show me what is in it.", "do not delete the branch"),
    ] {
        let words = person(text, "en");
        let mut talking = talking(r#"{"choices":{"language":"en"}}"#);
        talking.answer("a", ANSWER);
        talking.until("it speaks", 10.0, |tell| *tell == Tell::State { state: State::OnlySpeaking });
        thread::sleep(Duration::from_secs_f32(after));
        talking.room.say(&words);
        talking.until("it stops", 5.0, |tell| matches!(tell, Tell::Interrupted { .. }));
        let (_, text, _) = talking.turn(20.0);
        has(&text, &[first]);
        assert!(matches!(talking.told.last(), Some((_, Tell::Turn { check: true, .. }))), "it isn't sent by itself");
    }
}

#[test]
fn a_yes_by_voice_sends_what_was_read_back() {
    let [words, yes] = ["Please run only the first test.", "Yes, send it."].map(|text| person(text, "en"));
    let mut talking = talking(r#"{"choices":{"language":"en"}}"#);
    talking.answer("a", ANSWER);
    talking.until("it speaks", 10.0, |tell| *tell == Tell::State { state: State::OnlySpeaking });
    talking.room.say(&words);
    talking.until("words to check", 20.0, |tell| matches!(tell, Tell::Turn { check: true, .. }));
    talking.until("it has asked", 30.0, |tell| *tell == Tell::State { state: State::Listening });
    *STANDS_IN.lock().unwrap() = "Yes, send it.";
    talking.room.say(&yes);
    let (_, tell) = talking.until("the answer", 20.0, |tell| matches!(tell, Tell::Checked { .. } | Tell::Turn { .. }));
    *STANDS_IN.lock().unwrap() = "understood";
    assert_eq!(tell, Tell::Checked { send: true });
    if let Some(hex) = understands() {
        println!("played: {:?}", hex.write(&slower(&talking.room.played()), Some("en")).unwrap());
    }
}

#[test]
fn a_new_voice_in_the_middle_of_the_answer_loses_no_word() {
    let mut talking = talking("{}");
    let answer =
        "Wszystkie testy już przechodzą. Pierwszy był za wolny. Teraz trzyma plik w pamięci. Możemy iść dalej.";
    talking.answer("a", answer);
    talking.ask(Ask::AnswerDone { answer: "a".into(), part: 0 });
    talking.until("it speaks", 15.0, speaks);
    talking.wait(0.5);
    let choices = serde_json::from_str(r#"{"voices":{"pl":"supertonic-m"}}"#).unwrap();
    talking.ask(Ask::Choose { choices });
    // It is silent for a moment while the new voice is loaded, and goes on.
    talking.until("it has finished", 40.0, |tell| *tell == Tell::State { state: State::Listening });
    assert!(!talking.wait(2.0).iter().any(|tell| matches!(tell, Tell::State { .. })), "that was the end");
    if let Some(hex) = understands() {
        let written = hex.write(&slower(&talking.room.played()), Some("pl")).unwrap();
        println!("played: {written:?}");
        // Two short words are sometimes written as one.
        let letters = |text: &str| text.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect::<String>();
        assert_eq!(letters(&written), letters(answer));
    }
    if let Some(folder) = std::env::var_os("VOICE_OUT") {
        let sound = voice::sound::wav(&talking.room.played(), SPEAKS);
        std::fs::write(PathBuf::from(folder).join("changed.wav"), sound).unwrap();
    }
}

#[test]
fn hearing_a_sample_in_between_takes_no_voice_away() {
    let mut talking = talking("{}");
    talking.ask(Ask::Sample { voice: "supertonic-m".into() });
    // It was measured now, which is also when the voices are looked at again.
    let is_measured = |tell: &Tell| matches!(tell, Tell::Setup { voices, .. } if voices.iter().any(|voice| voice.id == "supertonic-m" && voice.measured.is_some()));
    talking.until("how fast it is", 20.0, is_measured);
    talking.until("the end of the sample", 20.0, |tell| *tell == Tell::State { state: State::Listening });
    for (id, text) in [("a", "Testy już przechodzą. "), ("b", "The tests pass now. ")] {
        // A problem fails the test.
        talking.answer(id, text);
        talking.ask(Ask::AnswerDone { answer: id.into(), part: 0 });
        talking.until("the answer", 20.0, speaks);
        talking.until("its end", 20.0, |tell| *tell == Tell::State { state: State::Listening });
    }
}

#[test]
fn stopping_closes_the_microphone_and_the_speaker_and_keeps_what_was_said() {
    for lock in [false, true] {
        let mut talking = talking("{}");
        talking.answer("a", ANSWER);
        talking.until("it speaks", 10.0, |tell| *tell == Tell::State { state: State::Speaking });
        assert_eq!(talking.room.open(), (true, true));
        // They are in the middle of a sentence.
        talking.room.say(&person("Please run only the first test, and then the second one.", "en"));
        talking.until("it hears them", 5.0, |tell| *tell == Tell::State { state: State::Hearing });
        thread::sleep(Duration::from_secs(1));
        if lock {
            talking.room.inside.lock().unwrap().locked.as_ref().unwrap()();
            talking.until("it says why", 1.0, |tell| *tell == Tell::Locked);
        } else {
            talking.ask(Ask::Stop);
        }
        talking.until("it is off", 1.0, |tell| *tell == Tell::State { state: State::Off });
        thread::sleep(Duration::from_millis(100));
        assert_eq!(talking.room.open(), (false, false), "locked: {lock}");
        let told: Vec<bool> = talking
            .told
            .iter()
            .filter_map(|(_, tell)| if let Tell::Microphone { open } = tell { Some(*open) } else { None })
            .collect();
        assert_eq!(told, [true, false], "the window knows");
        let (_, tell) = talking.until("what was said", 20.0, |tell| matches!(tell, Tell::Turn { .. }));
        assert!(matches!(tell, Tell::Turn { to, .. } if to == "1 here"));
        assert_eq!(talking.room.open(), (false, false));
    }
}

#[test]
fn a_held_key_opens_the_microphone_and_nothing_else_does() {
    let mut talking = talking(r#"{"choices":{"hold":true}}"#);
    let words = person("Please run only the first test.", "en");
    let seconds = words.len() as f32 / HEARS as f32;
    assert_eq!(talking.room.open(), (true, false));
    talking.ask(Ask::Hold { down: true });
    talking.until("it hears them", 5.0, |tell| *tell == Tell::State { state: State::Hearing });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(talking.room.open(), (true, true));
    talking.room.say(&words);
    thread::sleep(Duration::from_secs_f32(seconds + 0.2));
    talking.ask(Ask::Hold { down: false });
    // Somebody else goes on talking.
    talking.room.say(&person("And now I say something that is not for the agent.", "en"));
    let (_, text, _) = talking.turn(20.0);
    assert_eq!(talking.room.open(), (true, false));
    has(&text, &["first test"]);
    assert!(!text.contains("agent"), "{text}");
    assert!(!talking.wait(4.0).iter().any(|tell| matches!(tell, Tell::Turn { .. })));
}

#[test]
fn without_a_microphone_it_stops_and_says_so() {
    let mut talking = talking("{}");
    talking.answer("a", ANSWER);
    talking.until("it speaks", 10.0, |tell| *tell == Tell::State { state: State::Speaking });
    let microphone = {
        let mut room = talking.room.inside.lock().unwrap();
        room.unplugged = true;
        room.microphone.clone().unwrap()
    };
    microphone.lock().unwrap()(Sound::Failed("The microphone is gone".into()));
    for again in [false, true] {
        if again {
            talking.ask(Ask::Listen { to: "2 here".into(), pressed: true, name: "Lamps".into(), take: false });
        }
        let told = talking.wait(2.0);
        let is_problem = |tell: &Tell| matches!(tell, Tell::Problem { text } if text.contains("microphone"));
        assert_eq!(told.iter().filter(|tell| is_problem(tell)).count(), 1, "{told:?}");
        assert_eq!(told.last(), Some(&Tell::State { state: State::Off }), "{told:?}");
        assert_eq!(talking.room.open(), (false, false));
    }
}

/// `llama-server` runs beside this program, and any program can die or hang.
#[test]
fn a_voice_whose_program_dies_goes_on_and_one_that_hangs_is_silent_at_once() {
    let (store, catalog) = (store(), Catalog::read());
    store.install(&catalog, &catalog.pack("kokoro").unwrap(), &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    let mut voice = Voice::load(catalog.voice("kokoro").unwrap(), &catalog, &store, None).unwrap();
    let signal = |signal: &str| {
        let parent = std::process::id().to_string();
        assert!(
            std::process::Command::new("pkill")
                .args([signal, "-P", &parent, "llama-server"])
                .status()
                .unwrap()
                .success()
        );
    };
    let mut say = |wanted: &dyn Fn() -> bool| {
        let mut sound = Vec::new();
        let mut add = |piece: &[f32]| {
            sound.extend_from_slice(piece);
            wanted()
        };
        voice.speak("All of the tests pass now.", &mut add).unwrap();
        sound.len() as f32 / SPEAKS as f32
    };
    let whole = say(&|| true);
    assert!(whole > 1.0);
    signal("-KILL");
    let again = say(&|| true);
    assert!((again - whole).abs() < 0.2, "{again} s and not {whole} s");
    signal("-STOP");
    let begin = Instant::now();
    say(&|| begin.elapsed() < Duration::from_millis(200));
    assert!(begin.elapsed() < Duration::from_secs(1), "it took {:?} until it was silent", begin.elapsed());
    signal("-CONT");
    // It hangs, so it is started anew after a while.
    signal("-STOP");
    assert!((say(&|| true) - whole).abs() < 0.2);
}
