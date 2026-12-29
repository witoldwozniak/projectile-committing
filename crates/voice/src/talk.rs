//! The conversation: whose turn it is, what is said next and how much of it was heard. It has no clock, no threads and no
//! devices. The time is the sound itself, which comes in frames of 10 ms, and what has to be done elsewhere is put into
//! [`Talk::todo`]. So a test can play a whole conversation and know exactly what happens when.

use std::collections::{BTreeSet, VecDeque};
use std::mem::take;

use voice_wire::{Choices, Doing, Heard, Reading, State, Tell};

use crate::policy::Policy;
use crate::spoken::Sentences;
use crate::unfinished::{gives_leave, is_finished, is_unfinished};
use crate::{language, phrases};

/// Frames in a second.
pub const FRAMES: usize = 100;
/// What the models that hear work with.
pub const HEARS: usize = 16_000;
pub const HEARD_FRAME: usize = HEARS / FRAMES;
/// What the speaker gets.
pub const SPEAKS: usize = 48_000;
pub const SPOKEN_FRAME: usize = SPEAKS / FRAMES;

/// The mean square from which on a frame isn't silence.
const AUDIBLE: f32 = 1e-5;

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
    /// Did somebody talk in these last frames already, before they were noticed? Answered with [`Talk::looked_back`], before
    /// the next frame comes.
    LookBack {
        frames: usize,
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
    /// Opens or closes the microphone. Nothing is heard while it is closed.
    Microphone {
        open: bool,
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
    /// The thread that is talked with, as [`Talk::listen`] got it. None: nobody is listened to.
    to: Option<String>,
    /// Whether the microphone is open.
    ears: bool,
    /// The user talked for as long as a turn may be, and is asked before it goes on.
    paused: bool,
    told: State,
    /// How long it takes until what is played can be heard, in frames.
    delay: usize,

    /// The last moments, for the beginning of a turn.
    lead: VecDeque<f32>,
    /// Frames of speech lately, doubled. Silence takes away one at a time, so the gap in "Stop, wait" doesn't start the
    /// count anew.
    voiced: usize,
    speaks: bool,
    /// Frames since the voice began to speak before it could be told from the user's, and since it last did.
    unclear: Option<(usize, usize)>,
    /// Frames since the microphone was opened.
    open: usize,
    /// Frames of the app's own voice since the microphone was opened.
    learned: usize,
    turn: Option<Turn>,
    /// What was said and is over, while it is being written down. Nothing can be added to it.
    said: Vec<Said>,
    /// Counts turns and pauses, so that an answer that comes too late is known.
    count: u64,
    /// Frames since the user's last words were sent. None: something was said since, or they can't go on with them.
    sent: Option<usize>,
    /// The user had their say, and nothing has come back.
    waits: bool,

    writing: Option<Answer>,
    /// Pieces of answers that are complete, and answers that nobody wants to hear more of.
    complete: BTreeSet<Piece>,
    dropped: BTreeSet<String>,
    /// The newest answer.
    newest: Option<String>,
    /// What is said now, and after it.
    lines: VecDeque<Line>,
    /// The words that the user was asked about aloud. Whatever is said after that ends the question.
    asks: Option<Question>,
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

/// One text of an answer. Between two of them the agent works.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Piece {
    answer: String,
    part: usize,
}

struct Question {
    words: String,
    /// They heard them to the end, so they know what they say yes to.
    heard: bool,
    /// Frames of silence after the question.
    waits: usize,
}

struct Said {
    number: u64,
    to: String,
    over: Option<Heard>,
    check: bool,
    follows: bool,
}

struct Turn {
    /// The thread that was open when it began.
    to: String,
    sound: Vec<f32>,
    /// Frames of silence at the end.
    silent: usize,
    /// The pause that was judged, and whether it is the end.
    pause: Option<u64>,
    finished: bool,
    /// The model can't tell whether it is the end.
    unsure: bool,
    /// It is written down early, to see whether it is an answer that needs nothing more.
    guess: bool,
    /// It is being written down under this number.
    writing: Option<u64>,
    held: bool,
    /// What was written down, which may not be all, and after how many silent frames it is.
    waits: Option<(String, usize)>,
    /// It goes on with what was sent.
    follows: bool,
    /// Its beginning may be missing.
    check: bool,
    /// Frames from when the voice could be told from the user's to when they were noticed.
    clear: usize,
    /// What was heard of the answer that the user talked over.
    over: Option<Heard>,
}

struct Answer {
    piece: Piece,
    sentences: Sentences,
    text: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Answer(String),
    /// Read out, but nothing that the agent wrote.
    Aside,
    /// The user's own words, which they have to check, and the question after them.
    Words,
    Question,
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
            to: None,
            ears: false,
            paused: false,
            told: State::Off,
            delay,
            lead: VecDeque::new(),
            voiced: 0,
            speaks: false,
            unclear: None,
            open: 0,
            learned: 0,
            turn: None,
            said: Vec::new(),
            count: 0,
            sent: None,
            waits: false,
            writing: None,
            complete: BTreeSet::new(),
            dropped: BTreeSet::new(),
            newest: None,
            lines: VecDeque::new(),
            asks: None,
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

    /// Begins to listen for this thread, or goes on after a pause. `to` comes back with whatever is said from now on.
    pub fn listen(&mut self, to: String) {
        assert!(self.to.as_ref().is_none_or(|before| *before == to), "the other one is stopped first");
        self.to = Some(to);
        self.paused = false;
        self.quiet = 0;
        // Where a key is held, the microphone opens with the key.
        self.microphone(!self.choices.hold);
        self.tell_state();
    }

    /// Ends the conversation. What the user had begun to say is still written down, and comes with the thread it was for.
    pub fn stop(&mut self) {
        self.close_turn();
        self.microphone(false);
        self.to = None;
        self.paused = false;
        self.quiet();
        self.tell_state();
    }

    fn microphone(&mut self, open: bool) {
        (self.voiced, self.speaks) = (0, false);
        self.lead.clear();
        (self.unclear, self.open, self.sent) = (None, 0, None);
        if self.ears != open {
            self.ears = open;
            self.learned = 0;
            self.todo.push(Do::Microphone { open });
        }
    }

    /// Says nothing more of what it has.
    pub fn quiet(&mut self) {
        self.waits = false;
        self.doing = None;
        self.asks = None;
        self.end_answers();
        self.forget(|_| true);
        self.heard = None;
        self.tell_state();
    }

    /// What was asked about the user's words is decided.
    pub fn settled(&mut self) {
        self.asks = None;
        self.forget(|line| matches!(line.kind, Kind::Words | Kind::Question));
        self.tell_state();
    }

    /// Reads the user's words back to them, and asks whether to send them.
    fn ask_about(&mut self, words: String) {
        let known = language::of(&words).map_or_else(|| self.fallback(), str::to_owned);
        if words.chars().count() > self.policy.longest_read_back {
            let (language, text) = phrases::too_long(&known);
            self.push(Kind::Aside, text, language.into(), None, 0);
            return;
        }
        let (language, back, question) = phrases::check(&known, &words);
        self.push(Kind::Words, back, language.into(), None, 0);
        self.push(Kind::Question, question, language.into(), None, 1);
        self.asks = Some(Question { words, heard: false, waits: 0 });
    }

    /// Whether there is nothing left to play.
    pub fn is_silent(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn choose(&mut self, choices: Choices) {
        let before = std::mem::replace(&mut self.choices, choices);
        if before.hold != self.choices.hold && self.to.is_some() && !self.paused {
            self.close_turn();
            self.microphone(!self.choices.hold);
        }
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

    /// The key was pressed or let go. Nothing that is heard after that belongs to the turn.
    pub fn hold(&mut self, down: bool) {
        if self.to.is_none() || !self.choices.hold || down == self.turn.is_some() {
            return;
        }
        if down {
            self.microphone(true);
            self.begin_turn(true);
        } else {
            self.close_turn();
            self.microphone(false);
        }
        self.tell_state();
    }

    /// More of the text `part` of an answer.
    pub fn answer(&mut self, answer: &str, part: usize, text: &str) {
        let piece = Piece { answer: answer.to_owned(), part };
        if self.to.is_none() || self.dropped.contains(answer) || self.complete.contains(&piece) {
            return;
        }
        if let Some(before) = self.writing.as_ref().map(|writing| writing.piece.clone()).filter(|one| *one != piece) {
            self.answer_done(&before.answer, before.part);
        }
        self.newest = Some(answer.to_owned());
        self.doing = None;
        let answer =
            self.writing.get_or_insert_with(|| Answer { piece, sentences: Sentences::default(), text: String::new() });
        answer.text.push_str(text);
        let sentences = answer.sentences.write(text);
        self.say(sentences);
    }

    pub fn answer_done(&mut self, answer: &str, part: usize) {
        let piece = Piece { answer: answer.to_owned(), part };
        if self.writing.as_ref().is_none_or(|writing| writing.piece != piece) {
            return;
        }
        let rest = self.writing.as_mut().map(|answer| answer.sentences.end()).unwrap_or_default();
        self.say(rest);
        let answer = self.writing.take().expect("it was there");
        if answer.sentences.only_on_screen() {
            let (language, text) = phrases::on_screen(&self.fallback());
            self.push(Kind::Aside, text, language.into(), None, self.lines.len());
        }
        self.complete.insert(piece);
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
        if self.to.is_none() {
            return;
        }
        let known = match what {
            Reading::Question { text, .. } => language::of(text).map(str::to_owned),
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

    /// The sound from a moment before they began, if they did so before they were noticed. It is what the turn has so far.
    /// Empty: that can't be known.
    pub fn looked_back(&mut self, began: Option<Vec<f32>>) {
        if let (Some(turn), Some(sound)) = (&mut self.turn, began) {
            turn.check |= sound.is_empty() || sound.len() / HEARD_FRAME >= turn.clear;
            if !sound.is_empty() {
                turn.sound = sound;
            }
        }
    }

    /// How likely it is that the sentence before this pause was finished.
    pub fn judged(&mut self, pause: u64, finished: f32) {
        if let Some(turn) = &mut self.turn
            && turn.pause == Some(pause)
        {
            turn.finished = finished >= self.policy.finished;
            turn.unsure = finished >= self.policy.unsure;
        }
    }

    /// What was said, in letters.
    pub fn written(&mut self, number: u64, text: Result<String, String>) {
        if let Ok(text) = &text
            && self.goes_on(number, text)
        {
            return;
        }
        let said = if let Some(at) = self.said.iter().position(|said| said.number == number) {
            self.said.remove(at)
        } else if self.turn.as_ref().is_some_and(|turn| turn.writing == Some(number)) {
            let turn = self.turn.take().expect("it is being written down");
            Said { number, to: turn.to, over: turn.over, check: turn.check, follows: turn.follows }
        } else {
            // They went on talking, so this was only the beginning.
            return;
        };
        let text = match text {
            Ok(text) => text.trim().to_owned(),
            Err(why) => {
                self.todo.push(Do::Tell(Tell::Problem { text: why }));
                String::new()
            }
        };
        if !text.chars().any(char::is_alphanumeric) {
            self.was_no_one(said.over);
            self.tell_state();
            return;
        }
        // They were asked something, and this answers it. An answer whose own beginning may be missing doesn't count.
        let asked = self.asks.take().filter(|_| !said.check && self.to.as_ref() == Some(&said.to));
        if let Some(question) = asked
            && let Some(yes) = phrases::answer(&text)
        {
            self.forget(|line| matches!(line.kind, Kind::Words | Kind::Question));
            match (yes, question.heard) {
                // They don't know yet what they would send.
                (true, false) => self.ask_about(question.words),
                (true, true) => self.waits = true,
                (false, _) => {
                    let known = language::of(&text).map_or_else(|| self.fallback(), str::to_owned);
                    let (language, text) = phrases::not_sent(&known);
                    self.push(Kind::Aside, text, language.into(), None, 0);
                }
            }
            if !yes || question.heard {
                self.todo.push(Do::Tell(Tell::Checked { send: yes }));
            }
            self.tell_state();
            return;
        }
        if self.to.as_ref() == Some(&said.to) {
            if let Some(heard) = &said.over {
                self.drop_answer(&heard.answer.clone());
            }
            // What was read out and talked over isn't repeated either.
            self.forget(|line| match line.kind {
                Kind::Answer(_) => false,
                Kind::Aside => line.played > 0,
                Kind::Words | Kind::Question => true,
            });
            self.heard = None;
            // What isn't sent gets no answer.
            self.waits = !said.check;
            if said.check {
                // Who only talks may not look at the screen, where their words are now.
                self.ask_about(text.clone());
            }
        }
        self.sent = (!said.check && self.to.as_ref() == Some(&said.to)).then_some(0);
        self.todo.push(Do::Tell(Tell::Turn {
            to: said.to,
            text,
            heard: said.over,
            check: said.check,
            follows: said.follows,
        }));
        self.tell_state();
    }

    /// Whether the turn that this is of stops in the middle of a sentence. Then it isn't over until the longest pause is.
    fn goes_on(&mut self, number: u64, text: &str) -> bool {
        let language = language::of(text).map_or_else(|| self.fallback(), str::to_owned);
        let pause = self.policy.pause(self.choices.patience);
        let Some(turn) = self.turn.as_mut().filter(|turn| turn.writing == Some(number)) else { return false };
        let is_no = self.asks.is_some() && phrases::answer(text) == Some(false);
        let is_empty = !text.chars().any(char::is_alphanumeric);
        let until = if is_no || is_finished(text) || (is_empty && turn.over.is_some()) {
            // It does no harm if more was to come, or it was no one and the voice goes on.
            return false;
        } else if is_unfinished(text, &language) {
            frames(pause.longest)
        } else if turn.finished {
            return false;
        } else {
            // What gives leave has all the time for a condition.
            frames(if turn.unsure && !gives_leave(text) { pause.unsure } else { pause.longest })
        };
        if turn.silent >= until {
            return false;
        }
        (turn.writing, turn.guess) = (None, false);
        turn.waits = Some((text.to_owned(), until));
        self.tell_state();
        true
    }

    /// The sentence that was cut off for nothing is said from its beginning.
    fn was_no_one(&mut self, over: Option<Heard>) {
        // Unless somebody talks again already. Then it is that turn which has cut it off.
        if let Some(next) =
            self.said.first_mut().map(|said| &mut said.over).or(self.turn.as_mut().map(|turn| &mut turn.over))
        {
            *next = next.take().or(over);
            return;
        }
        if let Some(line) = self.lines.front_mut() {
            line.played = 0;
        }
        if over.is_some() {
            self.todo.push(Do::Tell(Tell::WentOn));
        }
    }

    /// Nobody wants to hear more of this answer, whatever still comes of it.
    fn drop_answer(&mut self, answer: &str) {
        self.dropped.insert(answer.to_owned());
        if self.writing.as_ref().is_some_and(|writing| writing.piece.answer == answer) {
            self.writing = None;
        }
        self.forget(|line| line.kind == Kind::Answer(answer.to_owned()));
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
                self.asks = None;
                self.waits = false;
            }
        }
        self.ask_for_sound();
        self.tell_state();
    }

    /// The next 10 ms that were heard.
    pub fn frame(&mut self, heard: &Frame) {
        assert_eq!(heard.sound.len(), HEARD_FRAME);
        if self.ears {
            self.hear(heard);
        }
        self.tell_state();
    }

    /// Passes 10 ms, which are counted by what is played.
    fn wait(&mut self) {
        let calm = !self.is_interrupted() && self.lines.is_empty();
        self.quiet = if calm { self.quiet + 1 } else { 0 };
        if calm && let Some(question) = &mut self.asks {
            question.waits += 1;
            if question.waits > frames(self.policy.question_waits) {
                self.asks = None;
            }
        }
        if self.to.is_some() && calm && !self.paused && self.quiet >= frames(self.policy.doing_after) {
            self.quiet = 0;
            if let Some(what) = self.doing.take() {
                let (language, text) = phrases::doing(&self.fallback(), what);
                self.push(Kind::Aside, text, language.into(), None, 0);
            }
        }
    }

    /// Whether the user has the word, so that nothing is said.
    fn is_interrupted(&self) -> bool {
        self.turn.is_some() || !self.said.is_empty()
    }

    fn hear(&mut self, heard: &Frame) {
        let speaking = self.turn.is_none() && self.lines.front().is_some_and(|line| line.played > 0);
        if let Some(speech) = heard.speech {
            let sure = if speaking { self.policy.sure_over_voice } else { self.policy.sure };
            self.speaks = speech >= if self.speaks { sure.silence } else { sure.speech };
        }
        self.voiced = if self.speaks { (self.voiced + 2).min(2 * FRAMES) } else { self.voiced.saturating_sub(1) };
        let talks = self.voiced >= 2 * frames(self.policy.begins_after);
        let own = speaking && !self.knows_its_echo();
        self.open += 1;
        self.sent = self.sent.map(|frames| frames + 1);
        let longest = frames(self.policy.pause(self.choices.patience).longest);
        self.unclear = match self.unclear {
            _ if own => Some((self.unclear.map_or(0, |(all, _)| all + 1), 0)),
            Some((all, since)) if since < longest => Some((all + 1, since + 1)),
            _ => None,
        };
        self.lead.extend(heard.sound);
        let keep = frames(self.policy.lead) * HEARD_FRAME;
        self.lead.drain(..self.lead.len().saturating_sub(keep));

        let Some(turn) = &mut self.turn else {
            if !self.choices.hold && !own && talks {
                self.begin_turn(false);
            }
            return;
        };
        turn.sound.extend_from_slice(heard.sound);
        if turn.sound.len() >= frames(self.policy.longest_turn) * HEARD_FRAME {
            // It ends once, and nothing more is heard until the user wants it.
            self.close_turn();
            self.microphone(false);
            self.paused = !self.choices.hold;
            self.todo.push(Do::Tell(Tell::TooLong));
            return;
        }
        if turn.held {
            return;
        }
        if self.speaks {
            turn.silent = 0;
            (turn.pause, turn.finished, turn.unsure) = (None, false, false);
            if self.voiced >= 2 * frames(self.policy.begins_after) {
                // They go on, so what is being written down isn't all of it.
                (turn.writing, turn.guess, turn.waits) = (None, false, None);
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
        let talked = (turn.sound.len() / HEARD_FRAME).saturating_sub(turn.silent + frames(self.policy.lead));
        let is_short = talked <= frames(self.policy.short_answer);
        let needed = match &turn.waits {
            Some((_, until)) => *until,
            None if turn.finished || is_short => frames(pause.pause),
            None => frames(if turn.unsure { pause.unsure } else { pause.longest }),
        };
        if turn.silent >= needed {
            match turn.waits.take() {
                Some((text, _)) => {
                    self.count += 1;
                    turn.writing = Some(self.count);
                    self.written(self.count, Ok(text));
                }
                None => {
                    turn.guess = is_short && !turn.finished;
                    self.end_turn();
                }
            }
        }
    }

    /// Whether it can tell its own voice from the user's.
    fn knows_its_echo(&self) -> bool {
        self.learned >= frames(self.policy.learns_echo)
    }

    fn begin_turn(&mut self, held: bool) {
        // The microphone was opened in the middle of a word, unless it was opened by the key that they press to talk.
        let late = !held && self.open <= frames(2.0 * self.policy.begins_after);
        let unclear = self.unclear.take().filter(|_| !held);
        if let Some((all, _)) = unclear {
            self.todo.push(Do::LookBack { frames: all });
        }
        let check = late || unclear.is_some_and(|(_, since)| since < frames(self.policy.doubts));
        let follows = !held && self.sent.take().is_some_and(|frames| frames <= self::frames(self.policy.goes_on));
        // Someone who talks again before it is written down has cut nothing off anew.
        let over = if self.said.is_empty() { self.stop_speaking() } else { None };
        if let Some(heard) = &over {
            self.todo.push(Do::Tell(Tell::Interrupted { heard: heard.clone() }));
        }
        self.turn = Some(Turn {
            to: self.to.clone().expect("the microphone is open for someone"),
            sound: self.lead.iter().copied().collect(),
            silent: 0,
            pause: None,
            finished: false,
            unsure: false,
            guess: false,
            writing: None,
            waits: None,
            follows,
            held,
            check,
            clear: unclear.map_or(0, |(_, since)| since),
            over,
        });
    }

    /// They seem to have finished. If they go on, it is still the same turn.
    fn end_turn(&mut self) {
        self.count += 1;
        let turn = self.turn.as_mut().expect("someone is talking");
        turn.writing = Some(self.count);
        self.todo.push(Do::Write { turn: self.count, sound: turn.sound.clone() });
    }

    /// The turn is over for good.
    fn close_turn(&mut self) {
        let Some(turn) = self.turn.take() else { return };
        if turn.sound.is_empty() {
            // The key was only touched.
            self.was_no_one(turn.over);
            return;
        }
        let number = turn.writing.unwrap_or_else(|| {
            self.count += 1;
            self.todo.push(Do::Write { turn: self.count, sound: turn.sound });
            self.count
        });
        self.said.push(Said { number, to: turn.to, over: turn.over, check: turn.check, follows: turn.follows });
    }

    /// How much of the answer was heard, if it is being read. It isn't played on while there is a turn.
    fn stop_speaking(&self) -> Option<Heard> {
        let read = |answer: &str| {
            self.writing.as_ref().is_some_and(|writing| writing.piece.answer == answer)
                || self.lines.iter().any(|line| line.kind == Kind::Answer(answer.to_owned()))
        };
        // One that was heard to its end wasn't interrupted.
        let mut heard = self.heard.clone().filter(|heard| read(&heard.answer));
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
        let id = answer.piece.answer.clone();
        let language = language::of(&answer.text).map_or_else(|| self.fallback(), str::to_owned);
        for text in sentences {
            self.push(Kind::Answer(id.clone()), text, language.clone(), None, self.lines.len());
        }
    }

    fn fallback(&self) -> String {
        self.choices.language.clone().unwrap_or_else(|| self.language.clone())
    }

    fn push(&mut self, kind: Kind, text: String, language: String, voice: Option<String>, at: usize) {
        if kind == Kind::Aside {
            // A "yes" after this could mean something else, such as an approval.
            self.settled();
        }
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
        self.lines.insert(at.min(self.lines.len()), line);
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
        self.writing = None;
        self.dropped.extend(self.newest.take());
        for line in &self.lines {
            if let Kind::Answer(id) = &line.kind {
                self.dropped.insert(id.clone());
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
        self.wait();
        let mut filled = 0;
        while filled < out.len() && !self.is_interrupted() {
            if self.gap > 0 {
                let silent = self.gap.min(out.len() - filled);
                self.gap -= silent;
                filled += silent;
                continue;
            }
            let Some(line) = self.lines.front_mut() else { break };
            if line.played == 0 && !matches!(line.kind, Kind::Words | Kind::Question) {
                // Whatever they say now is about this.
                self.asks = None;
            }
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
            // What they say now is about this.
            self.sent = None;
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
        let loudness = out.iter().map(|sample| sample * sample).sum::<f32>() / out.len() as f32;
        self.learned += usize::from(self.ears && loudness > AUDIBLE);
        self.tell_state();
    }

    fn was_heard(&mut self, line: Line) {
        if let (Kind::Words, Some(question)) = (&line.kind, &mut self.asks) {
            // A voice can say that it's done without having said anything.
            question.heard = line.sound.iter().any(|sample| sample * sample > AUDIBLE);
        }
        let Kind::Answer(id) = line.kind else { return };
        if self.heard.as_ref().is_none_or(|heard| heard.answer != id) {
            self.heard = Some(Heard { answer: id, text: String::new() });
        }
        join(&mut self.heard.as_mut().expect("it was just put there").text, &line.text);
    }

    fn tell_state(&mut self) {
        let speaking = self.lines.front().is_some_and(|line| !line.sound.is_empty());
        let state = match &self.turn {
            _ if self.to.is_none() && self.lines.is_empty() => State::Off,
            Some(turn) if turn.writing.is_none() || turn.guess => State::Hearing,
            Some(_) => State::Thinking,
            None if !self.said.is_empty() => State::Thinking,
            None if speaking || (self.gap > 0 && !self.lines.is_empty()) => {
                let interrupts = self.ears && !self.choices.hold && self.knows_its_echo();
                if interrupts { State::Speaking } else { State::OnlySpeaking }
            }
            None if self.waits || !self.lines.is_empty() => State::Thinking,
            None if self.paused => State::Paused,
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
