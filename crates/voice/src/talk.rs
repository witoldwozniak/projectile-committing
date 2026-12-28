//! The conversation: whose turn it is, what is said next and how much of it was heard. It has no clock, no threads and no
//! devices. The time is the sound itself, which comes in frames of 10 ms, and what has to be done elsewhere is put into
//! [`Talk::todo`]. So a test can play a whole conversation and know exactly what happens when.

use std::collections::{BTreeSet, VecDeque};
use std::mem::take;

use voice_wire::{Choices, Doing, Heard, Reading, State, Tell};

use crate::policy::Policy;
use crate::spoken::Sentences;
use crate::{language, phrases};

/// Frames in a second.
pub const FRAMES: usize = 100;
/// What the models that hear work with.
pub const HEARS: usize = 16_000;
pub const HEARD_FRAME: usize = HEARS / FRAMES;
/// What the speaker gets.
pub const SPEAKS: usize = 48_000;
pub const SPOKEN_FRAME: usize = SPEAKS / FRAMES;

/// Letters in a second of speech, to guess how long a sentence is that isn't complete yet.
const PACE: f32 = 15.0;

/// Something that takes a while and is done outside.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Tell(Tell),
    /// Is the sentence finished? Answered with [`Talk::judged`].
    Judge {
        pause: u64,
        sound: Vec<f32>,
    },
    /// Answered with [`Talk::written`].
    Write {
        turn: u64,
        sound: Vec<f32>,
    },
    /// Answered with [`Talk::sound`] and [`Talk::spoken`]. `voice` is one by name, otherwise the language's.
    Speak {
        line: u64,
        text: String,
        language: String,
        voice: Option<String>,
    },
    /// This line isn't needed any more.
    Forget {
        line: u64,
    },
}

/// What was heard in 10 ms.
pub struct Frame<'a> {
    /// Without the app's own voice.
    pub sound: &'a [f32],
    /// How sure it is that someone speaks. It is only known every few frames.
    pub speech: Option<f32>,
}

pub struct Talk {
    policy: Policy,
    choices: Choices,
    pub todo: Vec<Do>,
    open: bool,
    told: State,
    /// How long it takes until what is played can be heard, in frames.
    delay: usize,

    /// The last moments, for the beginning of a turn.
    lead: VecDeque<f32>,
    /// Frames of speech lately, doubled. Silence takes away one at a time, so the gap in "Stop, wait" doesn't start the
    /// count anew.
    voiced: usize,
    speaks: bool,
    turn: Option<Turn>,
    /// Counts turns and pauses, so that an answer that comes too late is known.
    count: u64,
    /// The user had their say, and nothing has come back.
    waits: bool,

    writing: Option<Answer>,
    /// Answers that nothing more is said of.
    over: BTreeSet<String>,
    /// What is said now, and after it.
    lines: VecDeque<Line>,
    /// What was said of the answer that is being read.
    heard: Option<Heard>,
    /// The language of what was said last.
    language: String,
    gap: usize,
    /// The last sample that was played, to end a sound without a click.
    last: f32,
    /// What the agent does, until it is said.
    doing: Option<Doing>,
    /// Frames since anybody said something.
    quiet: usize,
}

struct Turn {
    sound: Vec<f32>,
    /// Frames of silence at the end.
    silent: usize,
    /// The pause that was judged, and whether it is the end.
    pause: Option<u64>,
    finished: bool,
    /// It is being written down under this number.
    writing: Option<u64>,
    held: bool,
    /// What was heard of the answer that the user talked over.
    over: Option<Heard>,
}

struct Answer {
    id: String,
    sentences: Sentences,
    text: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Answer(String),
    /// Read out, but nothing that the agent wrote.
    Aside,
}

struct Line {
    id: u64,
    kind: Kind,
    text: String,
    language: String,
    voice: Option<String>,
    asked: bool,
    complete: bool,
    sound: Vec<f32>,
    played: usize,
}

impl Talk {
    pub fn new(policy: Policy, choices: Choices, delay: usize) -> Talk {
        Talk {
            policy,
            choices,
            todo: Vec::new(),
            open: false,
            told: State::Off,
            delay,
            lead: VecDeque::new(),
            voiced: 0,
            speaks: false,
            turn: None,
            count: 0,
            waits: false,
            writing: None,
            over: BTreeSet::new(),
            lines: VecDeque::new(),
            heard: None,
            language: "en".into(),
            gap: 0,
            last: 0.0,
            doing: None,
            quiet: 0,
        }
    }

    pub fn choices(&self) -> &Choices {
        &self.choices
    }

    /// The microphone is open.
    pub fn listen(&mut self) {
        self.open = true;
        self.quiet = 0;
        self.tell_state();
    }

    pub fn stop(&mut self) {
        self.open = false;
        self.turn = None;
        (self.voiced, self.speaks) = (0, false);
        self.lead.clear();
        self.quiet();
        self.tell_state();
    }

    /// Says nothing more of what it has.
    pub fn quiet(&mut self) {
        self.waits = false;
        self.doing = None;
        self.end_answers();
        self.forget(|_| true);
        self.heard = None;
        self.tell_state();
    }

    /// Whether there is nothing left to play.
    pub fn is_silent(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn choose(&mut self, choices: Choices) {
        let before = std::mem::replace(&mut self.choices, choices);
        if before.voices != self.choices.voices {
            self.say_again();
        }
    }

    /// Another voice speaks from the next sentence on. What the old one has made ahead is made again.
    pub fn say_again(&mut self) {
        for line in self.lines.iter_mut().filter(|line| line.played == 0 && line.asked && line.voice.is_none()) {
            if !line.complete {
                self.todo.push(Do::Forget { line: line.id });
            }
            self.count += 1;
            (line.id, line.asked, line.complete) = (self.count, false, false);
            line.sound.clear();
        }
        self.ask_for_sound();
    }

    pub fn hold(&mut self, down: bool) {
        if !self.open {
            return;
        }
        if down {
            match &mut self.turn {
                Some(turn) => (turn.held, turn.writing) = (true, None),
                None => self.begin_turn(true),
            }
        } else if self.turn.as_ref().is_some_and(|turn| turn.held) {
            self.end_turn();
        }
        self.tell_state();
    }

    pub fn answer(&mut self, id: &str, text: &str) {
        if !self.open || self.over.contains(id) {
            return;
        }
        if self.writing.as_ref().is_some_and(|answer| answer.id != id) {
            let before = self.writing.as_ref().expect("it was there").id.clone();
            self.answer_done(&before);
        }
        self.doing = None;
        let answer = self.writing.get_or_insert_with(|| Answer {
            id: id.to_owned(),
            sentences: Sentences::default(),
            text: String::new(),
        });
        answer.text.push_str(text);
        let sentences = answer.sentences.write(text);
        self.say(sentences);
    }

    pub fn answer_done(&mut self, id: &str) {
        if self.writing.as_ref().is_none_or(|answer| answer.id != id) {
            return;
        }
        let rest = self.writing.as_mut().map(|answer| answer.sentences.end()).unwrap_or_default();
        self.say(rest);
        let answer = self.writing.take().expect("it was there");
        if answer.sentences.only_on_screen() {
            let (language, text) = phrases::on_screen(&self.fallback());
            self.push(Kind::Aside, text, language.into(), None, self.lines.len());
        }
        self.over.insert(answer.id);
        // An answer without a word, such as one that failed, leaves nothing to wait for.
        self.waits &= !self.lines.is_empty();
        self.tell_state();
    }

    /// The agent has finished, whether it said something or not.
    pub fn idle(&mut self) {
        self.waits = false;
        self.doing = None;
        self.tell_state();
    }

    /// What the agent does. Only the newest is of interest.
    pub fn doing(&mut self, what: Doing) {
        self.doing = Some(what);
    }

    /// Says what the agent waits for, before anything else.
    pub fn read(&mut self, what: &Reading) {
        if !self.open {
            return;
        }
        let known = match what {
            Reading::Question { text } => language::of(text).map(str::to_owned),
            Reading::Approval { .. } => None,
        };
        let (language, text) = phrases::reading(&known.unwrap_or_else(|| self.fallback()), what);
        let next = usize::from(self.lines.front().is_some_and(|line| line.played > 0));
        self.push(Kind::Aside, text, language.into(), None, next);
    }

    /// One sentence in one voice, also while the microphone is closed.
    pub fn sample(&mut self, voice: String, language: String, text: String) {
        self.push(Kind::Aside, text, language, Some(voice), self.lines.len());
    }

    /// How likely it is that the sentence before this pause was finished.
    pub fn judged(&mut self, pause: u64, finished: f32) {
        if let Some(turn) = &mut self.turn
            && turn.pause == Some(pause)
        {
            turn.finished = finished >= self.policy.finished;
        }
    }

    /// What was said, in letters.
    pub fn written(&mut self, number: u64, text: Result<String, String>) {
        if self.turn.as_ref().is_none_or(|turn| turn.writing != Some(number)) {
            // They went on talking, so this was only the beginning.
            return;
        }
        let turn = self.turn.take().expect("it is being written down");
        let text = match text {
            Ok(text) => text.trim().to_owned(),
            Err(why) => {
                self.todo.push(Do::Tell(Tell::Problem { text: why }));
                String::new()
            }
        };
        if text.chars().any(char::is_alphanumeric) {
            if let Some(heard) = &turn.over {
                self.over.insert(heard.answer.clone());
                if self.writing.as_ref().is_some_and(|answer| answer.id == heard.answer) {
                    self.writing = None;
                }
                let id = heard.answer.clone();
                self.forget(|line| line.kind == Kind::Answer(id.clone()));
            }
            // What was read out and talked over isn't repeated either.
            self.forget(|line| line.kind == Kind::Aside && line.played > 0);
            self.heard = None;
            self.waits = true;
            self.todo.push(Do::Tell(Tell::Turn { text, heard: turn.over }));
        } else if turn.over.is_some() || !self.lines.is_empty() {
            // It was no one. The sentence that was cut off is said from its beginning.
            if let Some(line) = self.lines.front_mut() {
                line.played = 0;
            }
            if turn.over.is_some() {
                self.todo.push(Do::Tell(Tell::WentOn));
            }
        }
        self.tell_state();
    }

    /// More sound for a line, at [`SPEAKS`].
    pub fn sound(&mut self, line: u64, sound: &[f32]) {
        if let Some(line) = self.lines.iter_mut().find(|known| known.id == line) {
            line.sound.extend_from_slice(sound);
        }
    }

    pub fn spoken(&mut self, line: u64, result: Result<(), String>) {
        let Some(at) = self.lines.iter().position(|known| known.id == line) else { return };
        match result {
            Ok(()) => self.lines[at].complete = true,
            Err(why) => {
                self.todo.push(Do::Tell(Tell::Problem { text: why }));
                // The rest would fail as well, and half an answer is worse than one that is only on the screen.
                self.lines[at].complete = true;
                self.end_answers();
                self.forget(|line| line.voice.is_none());
                self.lines.retain(|known| known.id != line);
                self.heard = None;
                self.waits = false;
            }
        }
        self.ask_for_sound();
        self.tell_state();
    }

    /// The next 10 ms that were heard.
    pub fn frame(&mut self, heard: &Frame) {
        assert_eq!(heard.sound.len(), HEARD_FRAME);
        if self.open {
            self.hear(heard);
        }
        let calm = self.turn.is_none() && self.lines.is_empty();
        self.quiet = if calm { self.quiet + 1 } else { 0 };
        if self.open && calm && self.quiet >= frames(self.policy.doing_after) {
            self.quiet = 0;
            if let Some(what) = self.doing.take() {
                let (language, text) = phrases::doing(&self.fallback(), what);
                self.push(Kind::Aside, text, language.into(), None, 0);
            }
        }
        self.tell_state();
    }

    fn hear(&mut self, heard: &Frame) {
        self.lead.extend(heard.sound);
        let keep = frames(self.policy.lead) * HEARD_FRAME;
        self.lead.drain(..self.lead.len().saturating_sub(keep));
        let speaking = self.turn.is_none() && self.lines.front().is_some_and(|line| line.played > 0);
        if let Some(speech) = heard.speech {
            let sure = if speaking { self.policy.sure_over_voice } else { self.policy.sure };
            self.speaks = speech >= if self.speaks { sure.silence } else { sure.speech };
        }
        self.voiced = if self.speaks { (self.voiced + 2).min(2 * FRAMES) } else { self.voiced.saturating_sub(1) };

        let Some(turn) = &mut self.turn else {
            if !self.choices.hold && self.voiced >= 2 * frames(self.policy.begins_after) {
                self.begin_turn(false);
            }
            return;
        };
        turn.sound.extend_from_slice(heard.sound);
        if turn.held {
            if turn.sound.len() >= frames(self.policy.longest_turn) * HEARD_FRAME {
                self.end_turn();
            }
            return;
        }
        if self.speaks {
            turn.silent = 0;
            (turn.pause, turn.finished) = (None, false);
            if self.voiced >= 2 * frames(self.policy.begins_after) {
                // They go on, so what is being written down isn't all of it.
                turn.writing = None;
            }
        } else {
            turn.silent += 1;
        }
        if turn.writing.is_some() {
            return;
        }
        if turn.silent >= frames(self.policy.judged_after) && turn.pause.is_none() {
            self.count += 1;
            self.voiced = 0;
            turn.pause = Some(self.count);
            // The model looks at the last 8 seconds.
            let from = turn.sound.len().saturating_sub(8 * HEARS);
            self.todo.push(Do::Judge { pause: self.count, sound: turn.sound[from..].to_vec() });
        }
        let pause = self.policy.pause(self.choices.patience);
        let needed = if turn.finished { pause.pause } else { pause.longest };
        if turn.silent >= frames(needed) || turn.sound.len() >= frames(self.policy.longest_turn) * HEARD_FRAME {
            self.end_turn();
        }
    }

    fn begin_turn(&mut self, held: bool) {
        let over = self.stop_speaking();
        if let Some(heard) = &over {
            self.todo.push(Do::Tell(Tell::Interrupted { heard: heard.clone() }));
        }
        self.turn = Some(Turn {
            sound: self.lead.iter().copied().collect(),
            silent: 0,
            pause: None,
            finished: false,
            writing: None,
            held,
            over,
        });
    }

    fn end_turn(&mut self) {
        self.count += 1;
        let turn = self.turn.as_mut().expect("someone is talking");
        turn.writing = Some(self.count);
        turn.held = false;
        self.todo.push(Do::Write { turn: self.count, sound: turn.sound.clone() });
    }

    /// How much of the answer was heard, if it is being read. It isn't played on while there is a turn.
    fn stop_speaking(&self) -> Option<Heard> {
        let mut heard = self.heard.clone();
        if let Some(line) = self.lines.front()
            && let Kind::Answer(id) = &line.kind
            && line.played > 0
        {
            let played = line.played.saturating_sub(self.delay * SPOKEN_FRAME) as f32;
            let guess = line.text.chars().count() as f32 / PACE * SPEAKS as f32;
            let all = if line.complete { line.sound.len() as f32 } else { guess.max(line.sound.len() as f32) };
            // Long words take longer. The last one may have been cut off, and doesn't count.
            let letters = (line.text.chars().count() as f32 * played / all) as usize;
            let said = match line.text.char_indices().nth(letters) {
                Some((at, _)) if line.text[at..].starts_with(' ') => &line.text[..at],
                Some((at, _)) => line.text[..at].rsplit_once(' ').map_or("", |(before, _)| before),
                None => &line.text,
            };
            let heard = heard.get_or_insert_with(|| Heard { answer: id.clone(), text: String::new() });
            join(&mut heard.text, said);
        }
        heard
    }

    fn say(&mut self, sentences: Vec<String>) {
        let Some(answer) = &self.writing else { return };
        let id = answer.id.clone();
        let language = language::of(&answer.text).map_or_else(|| self.fallback(), str::to_owned);
        for text in sentences {
            self.push(Kind::Answer(id.clone()), text, language.clone(), None, self.lines.len());
        }
    }

    fn fallback(&self) -> String {
        self.choices.language.clone().unwrap_or_else(|| self.language.clone())
    }

    fn push(&mut self, kind: Kind, text: String, language: String, voice: Option<String>, at: usize) {
        self.count += 1;
        self.language.clone_from(&language);
        let line = Line {
            id: self.count,
            kind,
            text,
            language,
            voice,
            asked: false,
            complete: false,
            sound: Vec::new(),
            played: 0,
        };
        self.lines.insert(at, line);
        self.waits = false;
        self.ask_for_sound();
        self.tell_state();
    }

    /// One line at a time, and not too far ahead.
    fn ask_for_sound(&mut self) {
        if self.lines.iter().any(|line| line.asked && !line.complete) {
            return;
        }
        let ahead = self.policy.ahead + 1;
        if let Some(line) = self.lines.iter_mut().take(ahead).find(|line| !line.asked) {
            line.asked = true;
            self.todo.push(Do::Speak {
                line: line.id,
                text: line.text.clone(),
                language: line.language.clone(),
                voice: line.voice.clone(),
            });
        }
    }

    fn end_answers(&mut self) {
        if let Some(answer) = self.writing.take() {
            self.over.insert(answer.id);
        }
        for line in &self.lines {
            if let Kind::Answer(id) = &line.kind {
                self.over.insert(id.clone());
            }
        }
    }

    fn forget(&mut self, which: impl Fn(&Line) -> bool) {
        let todo = &mut self.todo;
        self.lines.retain(|line| {
            let gone = which(line);
            if gone && line.asked && !line.complete {
                todo.push(Do::Forget { line: line.id });
            }
            !gone
        });
        self.ask_for_sound();
    }

    /// The next 10 ms to play.
    pub fn play(&mut self, out: &mut [f32]) {
        assert_eq!(out.len(), SPOKEN_FRAME);
        out.fill(0.0);
        let mut filled = 0;
        while filled < out.len() && self.turn.is_none() {
            if self.gap > 0 {
                let silent = self.gap.min(out.len() - filled);
                self.gap -= silent;
                filled += silent;
                continue;
            }
            let Some(line) = self.lines.front_mut() else { break };
            let ready = &line.sound[line.played..];
            if ready.is_empty() {
                if !line.complete {
                    break;
                }
                let line = self.lines.pop_front().expect("it is the first");
                self.was_heard(line);
                self.gap = frames(self.policy.between_sentences) * SPOKEN_FRAME;
                self.ask_for_sound();
                continue;
            }
            let count = ready.len().min(out.len() - filled);
            out[filled..filled + count].copy_from_slice(&ready[..count]);
            line.played += count;
            filled += count;
        }
        if filled == 0 && self.last != 0.0 {
            // Cut off in the middle: down to nothing within the frame, or it clicks.
            let steps = out.len() as f32;
            for (at, sample) in out.iter_mut().enumerate() {
                *sample = self.last * (1.0 - at as f32 / steps).powi(4);
            }
            self.last = 0.0;
        } else {
            self.last = out[out.len() - 1];
        }
        self.tell_state();
    }

    fn was_heard(&mut self, line: Line) {
        let Kind::Answer(id) = line.kind else { return };
        let goes_on = self.writing.as_ref().is_some_and(|answer| answer.id == id)
            || self.lines.iter().any(|line| line.kind == Kind::Answer(id.clone()));
        if !goes_on {
            self.heard = None;
            return;
        }
        if self.heard.as_ref().is_none_or(|heard| heard.answer != id) {
            self.heard = Some(Heard { answer: id, text: String::new() });
        }
        join(&mut self.heard.as_mut().expect("it was just put there").text, &line.text);
    }

    fn tell_state(&mut self) {
        let speaking = self.lines.front().is_some_and(|line| !line.sound.is_empty());
        let state = match &self.turn {
            _ if !self.open && self.lines.is_empty() => State::Off,
            Some(turn) if turn.writing.is_none() => State::Hearing,
            Some(_) => State::Thinking,
            None if speaking || (self.gap > 0 && !self.lines.is_empty()) => State::Speaking,
            None if self.waits || !self.lines.is_empty() => State::Thinking,
            None => State::Listening,
        };
        if state != self.told {
            self.told = state;
            self.todo.push(Do::Tell(Tell::State { state }));
        }
    }

    pub fn take(&mut self) -> Vec<Do> {
        take(&mut self.todo)
    }
}

fn frames(seconds: f32) -> usize {
    (seconds * FRAMES as f32).round() as usize
}

fn join(text: &mut String, more: &str) {
    if !text.is_empty() && !more.is_empty() {
        text.push(' ');
    }
    text.push_str(more);
}

#[cfg(test)]
mod tests;
