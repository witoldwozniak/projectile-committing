use std::path::Path;

use ptts::checkpoint::{Checkpoint, ResolveOptions};
use ptts::preprocess::Lang;
use ptts::synth::{DeviceKind, Quant, SpeechOptions, Synth};

use super::{Model, Out, exists};

pub struct Phonon {
    synth: Synth,
}

const VOICE: &str = "chosen";

impl Phonon {
    pub fn load(model: &Path, voice: &Path) -> Result<Phonon, String> {
        exists(voice)?;
        let load = || -> ptts::Result<Synth> {
            let checkpoint = Checkpoint::resolve(model, ResolveOptions { quant: Quant::Q80, weights: None })?;
            checkpoint.builder(Lang::En).device(DeviceKind::Cpu).add_voice(VOICE, voice).build()
        };
        Ok(Phonon { synth: load().map_err(|why| format!("Phonon can't be loaded: {why}"))? })
    }
}

impl Model for Phonon {
    fn rate(&self) -> usize {
        self.synth.sample_rate() as usize
    }

    fn longest(&self) -> usize {
        300
    }

    fn speak(&mut self, text: &str, out: Out) -> Result<(), String> {
        let failed = |why| format!("Phonon couldn't speak: {why}");
        let options = SpeechOptions::default().voice(VOICE);
        for piece in self.synth.stream_with(text, &options).map_err(failed)? {
            if !out(&piece.map_err(failed)?) {
                break;
            }
        }
        Ok(())
    }
}
