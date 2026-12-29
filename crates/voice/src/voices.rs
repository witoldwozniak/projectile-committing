//! The voices behind one interface: a sentence goes in, and sound comes out as soon as there is some.

use std::path::Path;

use sonora_common_audio::push_sinc_resampler::PushSincResampler;

use crate::ears::Runtime;
use crate::store::{Catalog, Entry, Speaks, Store};
use crate::talk::{FRAMES, SPEAKS, SPOKEN_FRAME};
use crate::{aloud, polish};

mod llama;
mod phonon;
mod supertonic;

/// Gets each piece of sound, and says whether more is wanted. A voice that takes long also asks that with an empty piece.
pub type Out<'a> = &'a mut dyn FnMut(&[f32]) -> bool;

trait Model: Send {
    /// Samples in a second.
    fn rate(&self) -> usize;
    /// How many letters it can say at once.
    fn longest(&self) -> usize;
    fn speak(&mut self, text: &str, out: Out) -> Result<(), String>;
}

pub struct Voice {
    model: Box<dyn Model>,
    /// English words have to be written the Polish way.
    respell: bool,
    language: String,
}

impl Voice {
    /// Loads it, which can take seconds.
    pub fn load(entry: &Entry, catalog: &Catalog, store: &Store, runtime: Option<&Runtime>) -> Result<Voice, String> {
        let model: Box<dyn Model> = match &entry.speaks {
            Speaks::Phonon { model, voice } => Box::new(phonon::Phonon::load(&store.path(model), &store.path(voice))?),
            Speaks::Supertonic { model, style, language } => Box::new(supertonic::Supertonic::load(
                runtime.ok_or("ONNX Runtime isn't open")?,
                &store.path(model),
                &store.path(style),
                language,
            )?),
            Speaks::Llama { model, sound, voice, language, invented } => Box::new(llama::Llama::start(
                &store.path(catalog.program("llama.cpp")).join("llama-server"),
                &store.path(model),
                &store.path(sound),
                voice.clone(),
                language.clone(),
                invented.as_ref(),
            )?),
        };
        let mut model = model;
        // The first words take longer than all others, so they are said to nobody.
        model.speak("Test.", &mut |_| true)?;
        Ok(Voice { model, respell: !entry.knows_english, language: entry.language.clone() })
    }

    /// Says a sentence. The sound comes at [`SPEAKS`].
    pub fn speak(&mut self, text: &str, out: Out) -> Result<(), String> {
        let mut text = aloud::say(text, &self.language);
        if self.language == "pl" {
            text = polish::prepare(&text, self.respell);
        }
        let mut speed = Resampler::new(self.model.rate());
        for piece in pieces(&text, self.model.longest()) {
            let (mut wanted, mut samples) = (true, 0);
            self.model.speak(piece, &mut |sound| {
                samples += sound.len();
                wanted = out(&speed.push(sound));
                wanted
            })?;
            if !wanted {
                return Ok(());
            }
            if !could_be_all(piece, samples as f32 / self.model.rate() as f32) {
                return Err(
                    "The voice left out a part of a sentence. Read it on the screen, or choose another voice".into()
                );
            }
        }
        out(&speed.end());
        Ok(())
    }
}

/// Whether so many seconds are enough for the text. The fastest voice speaks 16 letters in a second.
fn could_be_all(text: &str, seconds: f32) -> bool {
    text.chars().filter(|c| c.is_alphanumeric()).count() as f32 <= 25.0 * seconds
}

/// Parts that aren't longer than that, cut where one would take a breath, or else between words.
fn pieces(text: &str, longest: usize) -> Vec<&str> {
    let mut all = Vec::new();
    let mut rest = text.trim();
    while let Some((limit, _)) = rest.char_indices().nth(longest) {
        let begin = &rest[..limit];
        // Only before a space, because "1,234" and "main.rs:421" are one word.
        let breath = [", ", "; ", ": ", "– "].iter().filter_map(|sign| begin.rfind(sign).map(|at| at + sign.len()));
        let at = breath.max().filter(|at| *at > limit / 3);
        let at = at.or(begin.rfind(' ')).filter(|at| *at > 0).unwrap_or(limit);
        all.push(rest[..at].trim());
        rest = rest[at..].trim();
    }
    if !rest.is_empty() {
        all.push(rest);
    }
    all
}

/// Changes the speed of samples to [`SPEAKS`], piece by piece.
struct Resampler {
    from: usize,
    change: Option<PushSincResampler>,
    waiting: Vec<f32>,
}

impl Resampler {
    fn new(rate: usize) -> Resampler {
        let from = rate / FRAMES;
        let change = (rate != SPEAKS).then(|| PushSincResampler::new(from, SPOKEN_FRAME));
        Resampler { from, change, waiting: Vec::new() }
    }

    fn push(&mut self, sound: &[f32]) -> Vec<f32> {
        let Some(change) = &mut self.change else { return sound.to_vec() };
        self.waiting.extend_from_slice(sound);
        let mut out = Vec::new();
        let whole = self.waiting.len() / self.from * self.from;
        for piece in self.waiting[..whole].chunks(self.from) {
            let mut changed = [0.0; SPOKEN_FRAME];
            change.resample(piece, &mut changed);
            out.extend(changed);
        }
        self.waiting.drain(..whole);
        out
    }

    fn end(&mut self) -> Vec<f32> {
        if self.waiting.is_empty() {
            return Vec::new();
        }
        let silence = vec![0.0; self.from - self.waiting.len()];
        self.push(&silence)
    }
}

fn exists(path: &Path) -> Result<(), String> {
    if path.exists() { Ok(()) } else { Err(format!("{} is missing. Download the voice again", path.display())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_sentence_is_cut_and_loses_nothing() {
        let sentence = "Najpierw sprawdziłem testy, potem dokumentację; ".repeat(25);
        for text in [&*sentence, &"słowo ".repeat(300), &"ż".repeat(1040), "krótko", ""] {
            let all = pieces(text, 300);
            assert!(all.iter().all(|piece| (1..=300).contains(&piece.chars().count())));
            let letters = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            assert_eq!(letters(&all.concat()), letters(text));
        }
    }

    #[test]
    fn a_long_sentence_is_never_cut_inside_a_number_or_a_name() {
        for word in ["1,234", "main.rs:421", "10:30", "a;b"] {
            // Wherever the limit falls.
            for before in 80..130 {
                let text = format!("{} {word} {}", "x".repeat(before), "and more words ".repeat(8));
                let all = pieces(&text, 120);
                assert!(all.len() > 1 && all.iter().any(|piece| piece.split(' ').any(|one| one == word)), "{all:?}");
            }
        }
    }

    /// Says nothing after so many letters, like a model that has a limit.
    struct Stops(usize, Vec<String>);

    impl Model for Stops {
        fn rate(&self) -> usize {
            SPEAKS
        }
        fn longest(&self) -> usize {
            100
        }
        fn speak(&mut self, text: &str, out: Out) -> Result<(), String> {
            self.1.push(text.to_owned());
            out(&vec![0.5; text.chars().count().min(self.0) * SPEAKS / 15]);
            Ok(())
        }
    }

    #[test]
    fn a_voice_that_leaves_something_out_says_so() {
        let text = "One two three four five six seven, ".repeat(20);
        for (stops, fine) in [(100, true), (20, false), (0, false)] {
            let mut voice = Voice { model: Box::new(Stops(stops, Vec::new())), respell: false, language: "en".into() };
            let mut samples = 0;
            let result = voice.speak(&text, &mut |sound| {
                samples += sound.len();
                true
            });
            assert_eq!(result.is_ok(), fine, "{stops}");
            assert!(!fine || samples / SPEAKS > 40, "all of it is said");
        }
        // Whoever is stopped has left nothing out.
        let mut voice = Voice { model: Box::new(Stops(1, Vec::new())), respell: false, language: "en".into() };
        assert!(voice.speak(&text, &mut |_| false).is_ok());
    }

    #[test]
    fn the_speed_changes_and_the_length_does_not() {
        for rate in [24_000, 44_100, 48_000] {
            let tone: Vec<f32> =
                (0..rate).map(|at| (at as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin()).collect();
            let mut resampler = Resampler::new(rate);
            let mut out: Vec<f32> = tone.chunks(777).flat_map(|piece| resampler.push(piece)).collect();
            out.extend(resampler.end());
            assert_eq!(out.len(), SPEAKS, "{rate}");
            // Still 440 swings in a second: 220 in the half after the filter has filled up.
            let ups = out[SPEAKS / 4..SPEAKS * 3 / 4].windows(2).filter(|two| two[0] < 0.0 && two[1] >= 0.0).count();
            assert!((219..=221).contains(&ups), "{rate}: {ups}");
        }
    }
}
