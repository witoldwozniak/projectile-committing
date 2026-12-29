//! Everything around the conversation in `talk.rs`: the devices, the models, each on a thread where it can't hold up the
//! sound, and what the window asks. All of it arrives here as one row of events.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use voice_wire::one::{self, Only, Taken, Who};
use voice_wire::{Ask, Choices, LISTENING, Measured, State, Tell, Voice as Known};

use crate::device::{Devices, Hear, Microphone, Sound, Speaker};
use crate::ears::{Detector, EndOfTurn, Runtime, first_words};
use crate::echo::Echo;
use crate::hex::Hex;
use crate::kept::Kept;
use crate::policy::Policy;
use crate::store::{Catalog, Entry, Store};
use crate::talk::{Do, FRAMES, Frame, HEARD_FRAME, SPEAKS, SPOKEN_FRAME, Talk};
use crate::voices::Voice;

/// So many pieces of 10 ms are on the way to the speaker, in case this is held up for a moment.
const AHEAD: usize = 4;
/// How long it takes until a piece is heard: those before it, what `pw-cat` and PipeWire hold, and the air.
const DELAY: usize = AHEAD + 7;

/// Where everything is.
pub struct Places {
    pub models: PathBuf,
    pub choices: PathBuf,
    /// Hex's own file.
    pub hex: PathBuf,
}

pub enum Event {
    Ask(Ask),
    /// The window is gone.
    End,
    /// From a device that was opened under this number.
    Device(u64, Sound),
    /// The screen was locked.
    Locked,
    /// Another window listens instead, for voice or to dictate.
    Moved(Who),
    /// The window said something that can't be understood.
    Unknown(String),
    Judged {
        pause: u64,
        finished: Result<f32, String>,
    },
    Written {
        turn: u64,
        text: Result<String, String>,
    },
    Sound {
        line: u64,
        sound: Vec<f32>,
    },
    Spoken {
        line: u64,
        voice: String,
        result: Result<Option<Measured>, String>,
    },
    Progress {
        what: String,
        done: u64,
        total: u64,
    },
    Installed {
        what: String,
        result: Result<(), String>,
    },
}

/// Runs until the window is gone. Every event comes through `events`, and `send` is its other end.
pub fn run(
    places: Places,
    devices: &dyn Devices,
    send: Sender<Event>,
    events: Receiver<Event>,
    tell: &mut dyn FnMut(Tell),
) -> Result<(), String> {
    let mut program = Program::new(places, devices, send)?;
    // From the beginning, because the screen can be locked while a voice is still being downloaded.
    program.watch_lock().ok();
    if let Err(why) = program.store.tidy() {
        program.problem(why);
    }
    program.tell_setup(tell);
    for event in events {
        if matches!(event, Event::End) {
            break;
        }
        program.take(event);
        program.work();
        program.tells.drain(..).for_each(&mut *tell);
    }
    Ok(())
}

struct Program<'a> {
    places: Places,
    devices: &'a dyn Devices,
    send: Sender<Event>,
    policy: Policy,
    catalog: Catalog,
    store: Store,
    kept: Kept,
    talk: Talk,
    tells: Vec<Tell>,

    runtime: Option<Runtime>,
    detector: Option<Detector>,
    echo: Echo,
    ears: Option<Sender<Job>>,
    speaking: Sender<Say>,
    /// The line that is still wanted from the voice.
    wanted: Arc<AtomicU64>,

    /// Counts the devices that were opened, so that sound of one that was closed is known as such.
    opened: u64,
    speaker: Option<(u64, Box<dyn Speaker>)>,
    microphone: Option<(u64, Box<dyn Microphone>)>,
    /// Whether there is a conversation. The microphone can be closed in it.
    listens: bool,
    /// While there is, no other window has one.
    only: Option<Only>,
    watches_lock: bool,
    /// The user knows that a locked screen may not be noticed.
    warned: bool,
    /// The download that runs, and what cancels it.
    installing: Option<(String, Arc<AtomicBool>)>,
    /// The voice of the last sample, which stays loaded beside those that are needed.
    sampled: Option<Entry>,
}

enum Job {
    WarmUp { language: Option<String> },
    Judge { pause: u64, sound: Vec<f32> },
    Write { turn: u64, sound: Vec<f32>, language: Option<String> },
}

enum Say {
    /// These voices are needed. Others are closed, because each takes a lot of memory.
    Keep(Vec<Entry>, Box<(Catalog, Store, Option<Runtime>)>),
    /// Nobody needs a voice for now. All are closed if that is so for this long.
    Rest(Duration),
    Line {
        line: u64,
        voice: String,
        text: String,
    },
}

impl Program<'_> {
    fn new(places: Places, devices: &dyn Devices, send: Sender<Event>) -> Result<Program<'_>, String> {
        let kept = Kept::read(&places.choices)?;
        let mut catalog = Catalog::read();
        let mut tells = Vec::new();
        for voice in &kept.added {
            // One that can't be used any more doesn't take the others away.
            if let Err(why) = catalog.add(voice.clone()) {
                tells.push(Tell::Problem { text: format!("A voice that you added is left out. {why}") });
            }
        }
        let policy = Policy::read();
        let wanted = Arc::new(AtomicU64::new(0));
        let (speaking, lines) = channel();
        let (out, still) = (send.clone(), wanted.clone());
        thread::spawn(move || speak(&lines, &out, &still));
        Ok(Program {
            store: Store { root: places.models.clone() },
            talk: Talk::new(policy.clone(), kept.choices.clone(), DELAY),
            places,
            devices,
            send,
            policy,
            catalog,
            kept,
            tells,
            runtime: None,
            detector: None,
            echo: Echo::new(),
            ears: None,
            speaking,
            wanted,
            opened: 0,
            speaker: None,
            microphone: None,
            listens: false,
            only: None,
            watches_lock: false,
            warned: false,
            installing: None,
            sampled: None,
        })
    }

    fn tell_setup(&mut self, tell: &mut dyn FnMut(Tell)) {
        self.setup();
        self.tells.drain(..).for_each(tell);
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Ask(ask) => {
                if let Err(why) = self.ask(ask) {
                    self.problem(why);
                }
            }
            Event::Device(number, sound) if self.is_open(number) => {
                if let Err(why) = self.device(sound) {
                    self.problem(why);
                    self.close();
                }
            }
            Event::Locked => {
                if self.listens {
                    self.tells.push(Tell::Locked);
                    self.close();
                }
            }
            Event::Moved(who) => {
                if self.listens {
                    self.tells.push(Tell::Moved { dictates: who == Who::Dictation });
                    self.close();
                }
            }
            Event::Unknown(why) => self.problem(format!("The window said something unknown: {why}")),
            Event::Judged { pause, finished } => match finished {
                Ok(finished) => self.talk.judged(pause, finished),
                Err(why) => self.problem(why),
            },
            Event::Written { turn, text } => self.talk.written(turn, text),
            Event::Sound { line, sound } => self.talk.sound(line, &sound),
            Event::Spoken { line, voice, result } => match result {
                Ok(measured) => {
                    self.talk.spoken(line, Ok(()));
                    if let Some(measured) = measured {
                        self.measured(voice, measured);
                    }
                }
                Err(why) => self.talk.spoken(line, Err(why)),
            },
            Event::Progress { what, done, total } => self.tells.push(Tell::Installing { what, done, total }),
            Event::Installed { what, result } => {
                let cancelled = self.installing.take().is_some_and(|(_, cancelled)| cancelled.load(Ordering::SeqCst));
                if let Err(why) = result.or_else(|why| if cancelled { Ok(()) } else { Err(why) }) {
                    self.problem(why);
                }
                self.tells.push(Tell::InstallEnded { what });
                self.setup();
                if self.listens {
                    self.load_voices();
                }
            }
            Event::Device(..) | Event::End => {}
        }
    }

    fn ask(&mut self, ask: Ask) -> Result<(), String> {
        match ask {
            Ask::Listen { to, pressed, name, take } => self.listen(to, pressed, &name, take)?,
            Ask::Stop => self.close(),
            Ask::Hold { down } => self.talk.hold(down),
            Ask::Answer { answer, part, text } => self.talk.answer(&answer, part, &text),
            Ask::AnswerDone { answer, part } => self.talk.answer_done(&answer, part),
            Ask::Idle => self.talk.idle(),
            Ask::Doing { what } => self.talk.doing(what),
            Ask::Read { what } => self.talk.read(&what),
            Ask::Quiet => self.talk.quiet(),
            Ask::Settled => self.talk.settled(),
            Ask::Choose { choices } => self.choose(choices)?,
            Ask::Install { what, licenses } => self.install(what, &licenses)?,
            Ask::Cancel { what } => {
                if let Some((_, cancelled)) = self.installing.as_ref().filter(|(running, _)| *running == what) {
                    cancelled.store(true, Ordering::SeqCst);
                }
            }
            Ask::Remove { voice } => self.remove(&voice)?,
            Ask::Add { voice } => {
                let voice: Entry =
                    serde_json::from_value(voice).map_err(|why| format!("The new voice can't be read: {why}"))?;
                self.catalog.add(voice.clone())?;
                self.kept.added.push(voice);
                self.keep()?;
            }
            Ask::Sample { voice } => self.sample(&voice)?,
        }
        Ok(())
    }

    fn watch_lock(&mut self) -> Result<(), String> {
        if !self.watches_lock {
            let send = Mutex::new(self.send.clone());
            let locked = move || drop(send.lock().expect("nobody panics with it").send(Event::Locked));
            self.devices.watch_lock(Box::new(locked))?;
            self.watches_lock = true;
        }
        Ok(())
    }

    fn listen(&mut self, to: String, pressed: bool, name: &str, take: bool) -> Result<(), String> {
        // In this order, so that a lock between the two is noticed as well.
        match self.watch_lock().and_then(|()| self.devices.is_locked()) {
            Ok(false) => {}
            Ok(true) => {
                self.tells.push(Tell::Locked);
                self.close();
                return Ok(());
            }
            Err(_) if !pressed => {
                self.tells.push(Tell::Unsure);
                return Ok(());
            }
            // Somebody is there now, and they know that they have to think of it themselves.
            Err(why) if !self.warned => {
                self.warned = true;
                self.problem(format!("{why}. So switch voice off before you leave the computer."));
            }
            Err(_) => {}
        }
        if self.listens {
            self.talk.listen(to);
            return Ok(());
        }
        let out = self.send.clone();
        // From here on it is let go of whenever something fails.
        let moved = move |who| _ = out.send(Event::Moved(who));
        let patience = if take { one::PATIENCE } else { Duration::ZERO };
        let lock = one::beside(&self.places.choices);
        let only = match one::take(&lock, &Who::Voice(name.into()), patience, moved)? {
            Taken::Here(only) => only,
            Taken::Elsewhere(who) => {
                let (name, dictates) = match who {
                    Who::Voice(name) => (name, false),
                    Who::Dictation => (String::new(), true),
                };
                self.tells.push(Tell::Elsewhere { name, dictates });
                return Ok(());
            }
        };
        let language = self.kept.choices.language.clone();
        Hex::new(self.places.hex.clone()).check(language.as_deref())?;
        self.tells.push(Tell::State { state: State::Starting });
        if let Err(why) = self.open_ears().and_then(|()| self.open_speaker()) {
            self.tells.push(Tell::State { state: State::Off });
            return Err(why);
        }
        (self.listens, self.only) = (true, Some(only));
        self.hear(Job::WarmUp { language });
        self.load_voices();
        self.talk.listen(to);
        Ok(())
    }

    fn open_ears(&mut self) -> Result<(), String> {
        let runtime = self.open_runtime()?;
        let [silero, smart_turn] = [self.listening_file("silero")?, self.listening_file("smart-turn")?];
        self.detector = Some(Detector::load(&runtime, &silero)?);
        if self.ears.is_none() {
            let end = EndOfTurn::load(&runtime, &smart_turn)?;
            let (send, jobs) = channel();
            let (out, hex) = (self.send.clone(), Hex::new(self.places.hex.clone()));
            thread::spawn(move || hear(&jobs, end, &hex, &out));
            self.ears = Some(send);
        }
        Ok(())
    }

    fn open_runtime(&mut self) -> Result<Runtime, String> {
        if let Some(runtime) = &self.runtime {
            return Ok(runtime.clone());
        }
        let runtime = Runtime::open(&self.store.path(self.catalog.program("onnxruntime")))?;
        self.runtime = Some(runtime.clone());
        Ok(runtime)
    }

    fn is_open(&self, number: u64) -> bool {
        self.speaker.as_ref().is_some_and(|(open, _)| *open == number)
            || self.microphone.as_ref().is_some_and(|(open, _)| *open == number)
    }

    /// A number for a device, and where it tells what it does.
    fn next_device(&mut self) -> (u64, Hear) {
        self.opened += 1;
        let (number, out) = (self.opened, self.send.clone());
        (number, Box::new(move |sound| out.send(Event::Device(number, sound)).is_ok()))
    }

    fn open_speaker(&mut self) -> Result<(), String> {
        self.speaker = None;
        let (number, hear) = self.next_device();
        self.speaker = Some((number, self.devices.speaker(hear)?));
        for _ in 0..AHEAD {
            self.play();
        }
        Ok(())
    }

    /// Closes it, and tells so.
    fn close_microphone(&mut self) {
        if self.microphone.take().is_some() {
            self.tells.push(Tell::Microphone { open: false });
        }
    }

    fn set_microphone(&mut self, open: bool) {
        self.close_microphone();
        if !open {
            return;
        }
        let (number, hear) = self.next_device();
        // What it heard before is no help any more.
        self.echo = Echo::new();
        match self.devices.microphone(hear) {
            Ok(microphone) => {
                self.microphone = Some((number, microphone));
                self.tells.push(Tell::Microphone { open: true });
            }
            Err(why) => {
                self.problem(why);
                self.close();
            }
        }
    }

    fn close(&mut self) {
        // What was said until now is still written down.
        self.talk.stop();
        self.speaker = None;
        self.close_microphone();
        self.listens = false;
        self.only = None;
        self.sampled = None;
        // A graphics card has better things to keep than a voice that nobody hears.
        let after = Duration::from_secs_f32(self.policy.unloaded_after);
        self.speaking.send(Say::Rest(after)).expect("it runs as long as this");
    }

    fn device(&mut self, sound: Sound) -> Result<(), String> {
        match sound {
            Sound::Failed(why) => return Err(why),
            Sound::Heard(sound) => {
                let clean = self.echo.clean(&sound);
                let detector = self.detector.as_mut().expect("it was loaded before the microphone was opened");
                let speech = detector.hear(&clean)?;
                self.talk.frame(&Frame { sound: &clean, speech });
            }
            Sound::Played { sound, asked } => {
                self.echo.played(&sound);
                // One comes for each one that is gone, so there are always as many on the way.
                if asked {
                    self.play();
                }
                if !self.listens && self.talk.is_silent() {
                    // The sample is over.
                    self.close();
                }
            }
        }
        Ok(())
    }

    fn play(&mut self) {
        let mut sound = vec![0.0; SPOKEN_FRAME];
        self.talk.play(&mut sound);
        self.speaker.as_mut().expect("it was opened").1.play(sound);
    }

    /// Carries out what the conversation wants.
    fn work(&mut self) {
        loop {
            let todo = self.talk.take();
            if todo.is_empty() {
                return;
            }
            for one in todo {
                match one {
                    Do::Tell(tell) => self.tells.push(tell),
                    Do::Microphone { open } => self.set_microphone(open),
                    Do::LookBack { frames } => {
                        let began = self.look_back(frames).unwrap_or_else(|why| {
                            self.problem(why);
                            // Nothing shows that they didn't.
                            Some(Vec::new())
                        });
                        self.talk.looked_back(began);
                    }
                    Do::Judge { pause, sound } => self.hear(Job::Judge { pause, sound }),
                    Do::Write { turn, sound } => {
                        let language = self.kept.choices.language.clone();
                        self.hear(Job::Write { turn, sound, language });
                    }
                    Do::Forget { line } => {
                        // Only if it isn't another one's turn already.
                        self.wanted.compare_exchange(line, 0, Ordering::SeqCst, Ordering::SeqCst).ok();
                    }
                    Do::Speak { line, text, language, voice } => {
                        let voice = match voice {
                            Some(voice) => Ok(voice),
                            None => self.voice_for(&language).map(|voice| voice.id.clone()),
                        };
                        match voice {
                            Ok(voice) => {
                                self.wanted.store(line, Ordering::SeqCst);
                                self.speaking.send(Say::Line { line, voice, text }).expect("it runs as long as this");
                            }
                            Err(why) => self.talk.spoken(line, Err(why)),
                        }
                    }
                }
            }
        }
    }

    /// The sound from where the user began, if that was in these last frames already.
    fn look_back(&mut self, frames: usize) -> Result<Option<Vec<f32>>, String> {
        let runtime = self.open_runtime()?;
        let mut detector = Detector::load(&runtime, &self.listening_file("silero")?)?;
        look_back(&self.echo, &mut detector, &self.policy, frames)
    }

    /// Where one of the models that hear is, by a part of its name.
    fn listening_file(&self, part: &str) -> Result<PathBuf, String> {
        let pack = self.catalog.pack(LISTENING)?;
        let file = pack.files.iter().find(|file| file.to.contains(part));
        Ok(self.store.path(&file.expect("the list names both models").to))
    }

    fn hear(&mut self, job: Job) {
        let ears = self.ears.as_ref().expect("they were opened before the microphone");
        ears.send(job).expect("it runs as long as this");
    }

    fn is_installed(&self, id: &str) -> bool {
        self.catalog.pack(id).is_ok_and(|pack| self.store.files(&pack).installed)
    }

    fn keeps_up(&self, id: &str) -> Option<bool> {
        self.kept.measured.get(id).map(|measured| self.policy.keeps_up.is_met(*measured))
    }

    /// The one that the user chose, or what the language starts with.
    fn speaks(&self, language: &str) -> Option<&Entry> {
        if let Some(id) = self.kept.choices.voices.get(language) {
            return self.catalog.voice(id);
        }
        let candidates = self.catalog.starts_with.get(language)?;
        let good = candidates.iter().find(|id| self.is_installed(id) && self.keeps_up(id) == Some(true));
        self.catalog.voice(good.or(candidates.last())?)
    }

    fn voice_for(&self, language: &str) -> Result<&Entry, String> {
        let voice =
            self.speaks(language).ok_or_else(|| format!("There is no voice for the language \"{language}\""))?;
        if !self.is_installed(&voice.id) {
            return Err(format!("The voice {} isn't downloaded yet. It is in the voice settings.", voice.name));
        }
        Ok(voice)
    }

    /// Loads the voices that are needed now, and closes the others.
    fn load_voices(&mut self) {
        let mut keep: Vec<Entry> = self.sampled.iter().cloned().collect();
        if self.listens {
            for language in self.catalog.starts_with.keys().chain(self.kept.choices.voices.keys()) {
                if let Ok(voice) = self.voice_for(language)
                    && keep.iter().all(|known| known.id != voice.id)
                {
                    keep.push(voice.clone());
                }
            }
        }
        self.keep_loaded(keep);
    }

    fn keep_loaded(&mut self, voices: Vec<Entry>) {
        if voices.iter().any(|voice| voice.needs.iter().any(|need| need == "onnxruntime"))
            && let Err(why) = self.open_runtime()
        {
            self.problem(why);
        }
        let tools = Box::new((self.catalog.clone(), self.store.clone(), self.runtime.clone()));
        self.speaking.send(Say::Keep(voices, tools)).expect("it runs as long as this");
    }

    fn choose(&mut self, choices: Choices) -> Result<(), String> {
        for (language, id) in &choices.voices {
            let voice = self.catalog.voice(id).ok_or_else(|| format!("There is no voice \"{id}\""))?;
            if voice.language != *language {
                return Err(format!("{} doesn't speak the language \"{language}\"", voice.name));
            }
            if !self.is_installed(id) {
                return Err(format!("{} isn't downloaded yet", voice.name));
            }
        }
        self.kept.choices = choices;
        self.keep()?;
        self.talk.choose(self.kept.choices.clone());
        Ok(())
    }

    fn sample(&mut self, id: &str) -> Result<(), String> {
        let voice = self.catalog.voice(id).ok_or_else(|| format!("There is no voice \"{id}\""))?.clone();
        if !self.is_installed(id) {
            return Err(format!("{} isn't downloaded yet", voice.name));
        }
        let text = self.catalog.samples.get(&voice.language).unwrap_or(&voice.name).clone();
        if self.speaker.is_none() {
            self.open_speaker()?;
        }
        let language = voice.language.clone();
        self.sampled = Some(voice);
        self.load_voices();
        self.talk.sample(id.to_owned(), language, text);
        Ok(())
    }

    fn install(&mut self, what: String, licenses: &[String]) -> Result<(), String> {
        let pack = self.catalog.pack(&what)?;
        if let Some(unseen) = pack.licenses.iter().find(|license| !licenses.contains(&license.name)) {
            return Err(format!("The license {} of {} has to be shown first", unseen.name, unseen.of));
        }
        match &self.installing {
            Some((running, _)) if *running == what => return Ok(()),
            // Two voices can share files, and only one may write them.
            Some(_) => return Err("Another download is running. Try again when it is done.".into()),
            None => {}
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        self.installing = Some((what.clone(), cancelled.clone()));
        let (store, catalog, send) = (self.store.clone(), self.catalog.clone(), self.send.clone());
        thread::spawn(move || {
            let mut last = Instant::now();
            let result = store.install(&catalog, &pack, &cancelled, &mut |done, total| {
                if last.elapsed() > Duration::from_millis(200) || done == total {
                    last = Instant::now();
                    send.send(Event::Progress { what: what.clone(), done, total }).ok();
                }
            });
            send.send(Event::Installed { what, result }).ok();
        });
        Ok(())
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        self.store.remove(&self.catalog, id)?;
        if self.kept.added.iter().any(|voice| voice.id == id) {
            self.kept.added.retain(|voice| voice.id != id);
            self.catalog.voices.retain(|voice| voice.id != id);
        }
        self.kept.choices.voices.retain(|_, chosen| chosen != id);
        self.kept.measured.remove(id);
        self.keep()?;
        self.talk.choose(self.kept.choices.clone());
        Ok(())
    }

    fn measured(&mut self, id: String, measured: Measured) {
        let new = self.kept.measured.get(&id).is_none_or(|known| {
            let far = |a: f32, b: f32| (a - b).abs() > 0.25 * a.max(b);
            far(known.speed, measured.speed) || (known.begins - measured.begins).abs() > 0.25
        });
        if new && self.catalog.voice(&id).is_some() {
            self.kept.measured.insert(id, measured);
            if let Err(why) = self.keep() {
                self.problem(why);
            }
        }
    }

    /// Saves what has changed, and tells the window.
    fn keep(&mut self) -> Result<(), String> {
        self.setup();
        if self.listens {
            // Another one may speak a language now.
            self.load_voices();
        }
        self.kept.write(&self.places.choices)
    }

    fn problem(&mut self, text: String) {
        self.tells.push(Tell::Problem { text });
    }

    fn setup(&mut self) {
        let listening = self.catalog.pack(LISTENING).expect("the list is tested");
        let voices = self.catalog.voices.iter().map(|voice| Known {
            id: voice.id.clone(),
            name: voice.name.clone(),
            language: voice.language.clone(),
            files: self.store.files(&self.catalog.pack(&voice.id).expect("only complete ones are in the list")),
            chosen: self.speaks(&voice.language).is_some_and(|chosen| chosen.id == voice.id),
            graphics: voice.graphics,
            added: self.kept.added.iter().any(|added| added.id == voice.id),
            measured: self.kept.measured.get(&voice.id).copied(),
            keeps_up: self.keeps_up(&voice.id),
        });
        let setup = Tell::Setup {
            choices: self.kept.choices.clone(),
            listening: self.store.files(&listening),
            voices: voices.collect(),
        };
        self.tells.push(setup);
    }
}

/// See [`Do::LookBack`]. The recording is cleaned once more, because the canceller may have taken away what is looked for.
pub fn look_back(
    echo: &Echo,
    detector: &mut Detector,
    policy: &Policy,
    frames: usize,
) -> Result<Option<Vec<f32>>, String> {
    let sound = echo.clean_again(frames);
    if sound.len() < frames * HEARD_FRAME {
        // So much isn't kept, so nothing shows that they didn't.
        return Ok(Some(sound));
    }
    let known = (policy.doubts * FRAMES as f32) as usize;
    first_words(detector, &sound, known, policy.sure_over_voice.speech)
}

fn hear(jobs: &Receiver<Job>, mut end: EndOfTurn, hex: &Hex, out: &Sender<Event>) {
    for job in jobs {
        let event = match job {
            Job::WarmUp { language } => {
                hex.warm_up(language.as_deref());
                continue;
            }
            Job::Judge { pause, sound } => Event::Judged { pause, finished: end.judge(&sound) },
            Job::Write { turn, sound, language } => {
                Event::Written { turn, text: hex.write(&sound, language.as_deref()) }
            }
        };
        if out.send(event).is_err() {
            return;
        }
    }
}

fn speak(jobs: &Receiver<Say>, out: &Sender<Event>, wanted: &AtomicU64) {
    let mut loaded: Vec<(String, Result<Voice, String>)> = Vec::new();
    let mut rest = None;
    loop {
        let job = match rest.take() {
            Some(after) => jobs.recv_timeout(after),
            None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let job = match job {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                loaded.clear();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match job {
            Say::Rest(after) => rest = Some(after),
            Say::Keep(voices, tools) => {
                loaded.retain(|(id, voice)| voice.is_ok() && voices.iter().any(|voice| voice.id == *id));
                let (catalog, store, runtime) = *tools;
                for voice in voices {
                    if loaded.iter().all(|(id, _)| *id != voice.id) {
                        loaded.push((voice.id.clone(), Voice::load(&voice, &catalog, &store, runtime.as_ref())));
                    }
                }
            }
            Say::Line { line, voice, text } => {
                if wanted.load(Ordering::SeqCst) != line {
                    continue;
                }
                let result = match loaded.iter_mut().find(|(id, _)| *id == voice) {
                    Some((_, Ok(voice))) => say(voice, line, &text, out, wanted),
                    Some((_, Err(why))) => Err(why.clone()),
                    None => Err(format!("The voice {voice} isn't loaded")),
                };
                if wanted.load(Ordering::SeqCst) == line && out.send(Event::Spoken { line, voice, result }).is_err() {
                    return;
                }
            }
        }
    }
}

fn say(
    voice: &mut Voice,
    line: u64,
    text: &str,
    out: &Sender<Event>,
    wanted: &AtomicU64,
) -> Result<Option<Measured>, String> {
    let begin = Instant::now();
    let (mut begins, mut samples) = (0.0, 0);
    voice.speak(text, &mut |sound| {
        let wanted = wanted.load(Ordering::SeqCst) == line;
        if sound.is_empty() {
            // A voice that takes long only asks whether it should go on.
            return wanted;
        }
        if samples == 0 {
            begins = begin.elapsed().as_secs_f32();
        }
        samples += sound.len();
        wanted && out.send(Event::Sound { line, sound: sound.to_vec() }).is_ok()
    })?;
    let seconds = samples as f32 / SPEAKS as f32;
    // A single word says little about the speed.
    Ok((seconds >= 1.0).then(|| Measured { begins, speed: seconds / begin.elapsed().as_secs_f32() }))
}

const _: () = assert!(SPOKEN_FRAME * FRAMES == SPEAKS);

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing may be opened here. It says whether the screen is locked, if it knows.
    struct None(Option<bool>);

    impl Devices for None {
        fn speaker(&self, _: Hear) -> Result<Box<dyn Speaker>, String> {
            panic!("nobody asked for sound")
        }
        fn microphone(&self, _: Hear) -> Result<Box<dyn Microphone>, String> {
            panic!("nobody asked to listen")
        }
        fn watch_lock(&self, _: Box<dyn Fn() + Send + Sync>) -> Result<(), String> {
            Ok(())
        }
        fn is_locked(&self) -> Result<bool, String> {
            self.0.ok_or("Nobody says it".into())
        }
    }

    /// What the program tells when it is asked this, with no models there.
    fn tells(name: &str, asks: Vec<Ask>) -> Vec<Tell> {
        tells_with(None(Some(false)), name, asks)
    }

    fn tells_with(devices: None, name: &str, asks: Vec<Ask>) -> Vec<Tell> {
        let folder = std::env::temp_dir().join(format!("voice-program-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let tells = tells_in(&folder, devices, asks);
        std::fs::remove_dir_all(folder).unwrap();
        tells
    }

    fn tells_in(folder: &std::path::Path, devices: None, asks: Vec<Ask>) -> Vec<Tell> {
        let places =
            Places { models: folder.join("models"), choices: folder.join("voice.json"), hex: folder.join("hex.json") };
        let (send, events) = channel();
        for ask in asks {
            send.send(Event::Ask(ask)).unwrap();
        }
        send.send(Event::End).unwrap();
        let mut tells = Vec::new();
        run(places, &devices, send, events, &mut |tell| tells.push(tell)).unwrap();
        tells
    }

    #[test]
    fn nothing_is_downloaded_without_every_license() {
        for (name, licenses) in [("no", vec![]), ("one", vec!["MIT".to_owned()])] {
            let tells = tells(name, vec![Ask::Install { what: LISTENING.into(), licenses }]);
            let [Tell::Setup { .. }, Tell::Problem { text }] = &tells[..] else { panic!("{tells:?}") };
            assert!(text.contains("has to be shown first"), "{text}");
        }
    }

    #[test]
    fn it_does_not_listen_while_the_screen_is_locked_or_may_be() {
        let listen = |pressed| vec![Ask::Listen { to: "1 here".into(), pressed, name: "Lamps".into(), take: false }];
        for (locked, pressed, expected) in [
            (Some(true), false, "Locked"),
            (Some(true), true, "Locked"),
            (Option::None, false, "Unsure"),
            (Option::None, true, "Nobody says it|Hex isn't running"),
            // From here on it is about Hex, which comes next.
            (Some(false), false, "Hex isn't running"),
        ] {
            let told = tells_with(None(locked), "locked", listen(pressed));
            let expected: Vec<&str> = expected.split('|').collect();
            assert_eq!(told.len(), 1 + expected.len(), "{told:?}");
            for (told, expected) in told[1..].iter().zip(expected) {
                assert!(format!("{told:?}").contains(expected), "{locked:?} {pressed}: {told:?}");
            }
        }
    }

    #[test]
    fn it_does_not_listen_while_another_window_does() {
        let folder = std::env::temp_dir().join(format!("voice-program-elsewhere-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (who, expected) in [(Who::Voice("Rooms".into()), ("Rooms", false)), (Who::Dictation, ("", true))] {
            let taken = one::take(&folder.join("voice.lock"), &who, Duration::ZERO, |_| {}).unwrap();
            let Taken::Here(_other) = taken else { panic!("nobody listens yet") };
            let listen = Ask::Listen { to: "1 here".into(), pressed: true, name: "Lamps".into(), take: false };
            let told = tells_in(&folder, None(Some(false)), vec![listen]);
            let [Tell::Elsewhere { name, dictates }] = &told[1..] else { panic!("{told:?}") };
            assert_eq!((&**name, *dictates), expected);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The models aren't there in this test, so it is put into the middle of a conversation.
    #[test]
    fn it_lets_go_of_the_microphone_when_it_stops_and_when_another_window_listens() {
        let folder = std::env::temp_dir().join(format!("voice-program-lets-go-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (event, told) in [
            (Event::Ask(Ask::Stop), Option::None),
            (Event::Moved(Who::Dictation), Some(true)),
            (Event::Moved(Who::Voice("Rooms".into())), Some(false)),
        ] {
            let places = Places {
                models: folder.join("models"),
                choices: folder.join("voice.json"),
                hex: folder.join("hex.json"),
            };
            let devices = self::None(Some(false));
            let mut program = Program::new(places, &devices, channel().0).unwrap();
            let take = |who: &Who| one::take(&folder.join("voice.lock"), who, Duration::ZERO, |_| {}).unwrap();
            let Taken::Here(only) = take(&Who::Voice("Lamps".into())) else { panic!("nobody has it") };
            (program.listens, program.only) = (true, Some(only));
            assert!(matches!(take(&Who::Dictation), Taken::Elsewhere(_)));
            program.take(event);
            assert!(matches!(take(&Who::Dictation), Taken::Here(_)), "it is free");
            let says = program.tells.iter().find_map(|tell| match tell {
                Tell::Moved { dictates } => Some(*dictates),
                _ => Option::None,
            });
            assert_eq!(says, told);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_voice_that_is_not_there_cannot_be_chosen_or_heard() {
        let choices = Choices { voices: [("pl".to_owned(), "reverb".to_owned())].into(), ..Choices::default() };
        let tells = tells("choose", vec![Ask::Choose { choices }, Ask::Sample { voice: "phonon".into() }]);
        let problems = tells.iter().filter(|tell| matches!(tell, Tell::Problem { .. })).count();
        assert_eq!((problems, tells.len()), (2, 3), "{tells:?}");
    }
}
