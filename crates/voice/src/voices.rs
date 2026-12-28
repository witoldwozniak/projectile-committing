//! The voices behind one interface: a sentence goes in, and sound comes out as soon as there is some.

use std::path::Path;

use sonora_common_audio::push_sinc_resampler::PushSincResampler;

use crate::ears::Runtime;
use crate::polish;
use crate::store::{Entry, Speaks, Store};
use crate::talk::{FRAMES, SPEAKS, SPOKEN_FRAME};

mod llama;
mod phonon;
mod supertonic;

/// Gets each piece of sound, and says whether more is wanted.
pub type Out<'a> = &'a mut dyn FnMut(&[f32]) -> bool;

trait Model: Send {
    /// Samples in a second.
    fn rate(&self) -> usize;
    fn speak(&mut self, text: &str, out: Out) -> Result<(), String>;
}

pub struct Voice {
    model: Box<dyn Model>,
    /// English words have to be written the Polish way.
    respell: bool,
    polish: bool,
}

impl Voice {
    /// Loads it, which can take seconds.
    pub fn load(entry: &Entry, store: &Store, runtime: &Runtime) -> Result<Voice, String> {
        let model: Box<dyn Model> = match &entry.speaks {
            Speaks::Phonon { model, voice } => Box::new(phonon::Phonon::load(&store.path(model), &store.path(voice))?),
            Speaks::Supertonic { model, style, language } => {
                Box::new(supertonic::Supertonic::load(runtime, &store.path(model), &store.path(style), language)?)
            }
            Speaks::Llama { model, sound, voice, language, invented } => Box::new(llama::Llama::start(
                &program(store)?,
                &store.path(model),
                &store.path(sound),
                voice.clone(),
                language.clone(),
                invented.as_ref(),
            )?),
        };
        let polish = entry.language == "pl";
        Ok(Voice { model, respell: polish && !entry.knows_english, polish })
    }

    /// Says a sentence. The sound comes at [`SPEAKS`].
    pub fn speak(&mut self, text: &str, out: Out) -> Result<(), String> {
        let text = match (self.polish, self.respell) {
            (true, respell) => polish::prepare(text, respell),
            (false, _) => text.to_owned(),
        };
        let mut speed = Resampler::new(self.model.rate());
        let mut wanted = true;
        self.model.speak(&text, &mut |sound| {
            wanted = out(&speed.push(sound));
            wanted
        })?;
        if wanted {
            out(&speed.end());
        }
        Ok(())
    }
}

fn program(store: &Store) -> Result<std::path::PathBuf, String> {
    // Whichever version the list names.
    let found = std::fs::read_dir(&store.root)
        .map_err(|why| format!("{} can't be read: {why}", store.root.display()))?
        .filter_map(|entry| Some(entry.ok()?.path().join("llama-server")))
        .filter(|path| path.exists())
        .max();
    found.ok_or_else(|| "llama-server isn't downloaded".into())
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
