//! The models that hear. Silero VAD says whether someone speaks, 31 times a second, and Smart Turn whether the sentence
//! before a pause was finished. Both work on the sound and not on words, and both run on the processor.

use std::f32::consts::PI;
use std::path::Path;
use std::sync::{Arc, Mutex};

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::talk::{HEARD_FRAME, HEARS};

/// The library that runs the models. It is downloaded with them.
#[derive(Clone)]
pub struct Runtime {
    environment: Environment,
}

/// The library allows only one in a process, so whoever opens it again gets the same.
static OPENED: Mutex<Option<Runtime>> = Mutex::new(None);

impl Runtime {
    pub fn open(folder: &Path) -> Result<Runtime, String> {
        let mut opened = OPENED.lock().expect("nobody panics with it");
        if let Some(runtime) = &*opened {
            return Ok(runtime.clone());
        }
        let library = folder.join("lib/libonnxruntime.so");
        let builder = ort::init_from(&library).map_err(|why| format!("ONNX Runtime can't be opened: {why}"))?;
        let environment =
            builder.with_telemetry(false).build().map_err(|why| format!("ONNX Runtime can't start: {why}"))?;
        let runtime = Runtime { environment };
        *opened = Some(runtime.clone());
        Ok(runtime)
    }

    pub fn session(&self, path: &Path, threads: usize) -> Result<Session, String> {
        let load = || Session::builder(&self.environment)?.with_intra_threads(threads)?.commit_from_file(path);
        load().map_err(|why: ort::Error| format!("{} can't be loaded: {why}", path.display()))
    }
}

/// Tells speech from everything else.
pub struct Detector {
    model: Session,
    /// The model wants the end of the window before in front of each new one.
    window: Vec<f32>,
    state: Vec<f32>,
}

const WINDOW: usize = 512;
const BEFORE: usize = 64;

impl Detector {
    pub fn load(runtime: &Runtime, path: &Path) -> Result<Detector, String> {
        Ok(Detector { model: runtime.session(path, 1)?, window: vec![0.0; BEFORE], state: vec![0.0; 2 * 128] })
    }

    /// How sure it is, once there is enough new sound to tell.
    pub fn hear(&mut self, sound: &[f32]) -> Result<Option<f32>, String> {
        self.window.extend_from_slice(sound);
        if self.window.len() < BEFORE + WINDOW {
            return Ok(None);
        }
        let speech = self.judge().map_err(|why| format!("Listening failed: {why}"))?;
        self.window.drain(..WINDOW);
        Ok(Some(speech))
    }

    fn judge(&mut self) -> ort::Result<f32> {
        let window = self.window[..BEFORE + WINDOW].to_vec();
        let out = self.model.run(ort::inputs![
            "input" => Tensor::from_array(([1, BEFORE + WINDOW], window))?,
            "state" => Tensor::from_array(([2, 1, 128], self.state.clone()))?,
            "sr" => Tensor::from_array(([1], vec![HEARS as i64]))?,
        ])?;
        let speech = out["output"].try_extract_tensor::<f32>()?.1[0];
        self.state = out["stateN"].try_extract_tensor::<f32>()?.1.to_vec();
        Ok(speech)
    }
}

/// The sound from where somebody begins to talk, if they do so before its last `known` frames, where they talk for sure.
/// `quiet` is how sure it has to be. The sound that is given back begins a little earlier.
pub fn first_words(
    detector: &mut Detector,
    sound: &[f32],
    known: usize,
    quiet: f32,
) -> Result<Option<Vec<f32>>, String> {
    let before = sound.len().saturating_sub(known * HEARD_FRAME) / HEARD_FRAME;
    for (at, frame) in sound.as_chunks::<HEARD_FRAME>().0.iter().take(before).enumerate() {
        if detector.hear(frame)?.is_some_and(|speech| speech >= quiet) {
            return Ok(Some(sound[at.saturating_sub(known) * HEARD_FRAME..].to_vec()));
        }
    }
    Ok(None)
}

/// Tells a finished sentence from a pause to think.
pub struct EndOfTurn {
    model: Session,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    filters: Vec<Vec<(usize, f32)>>,
}

const SECONDS: usize = 8;
const FFT: usize = 400;
const HOP: usize = 160;
const MELS: usize = 80;
const COLUMNS: usize = SECONDS * HEARS / HOP;

impl EndOfTurn {
    pub fn load(runtime: &Runtime, path: &Path) -> Result<EndOfTurn, String> {
        Ok(EndOfTurn {
            model: runtime.session(path, 2)?,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            window: (0..FFT).map(|at| 0.5 - 0.5 * (2.0 * PI * at as f32 / FFT as f32).cos()).collect(),
            filters: filters(),
        })
    }

    /// How likely it is that they have finished, from 0 to 1.
    pub fn judge(&mut self, sound: &[f32]) -> Result<f32, String> {
        let input = self.look(sound);
        let run = |model: &mut Session| -> ort::Result<f32> {
            let input = Tensor::from_array(([1, MELS, COLUMNS], input))?;
            let out = model.run(ort::inputs!["input_features" => input])?;
            Ok(out["logits"].try_extract_tensor::<f32>()?.1[0])
        };
        run(&mut self.model).map_err(|why| format!("Finding the end of a sentence failed: {why}"))
    }

    /// The picture of the sound that Whisper's encoder reads: the last 8 seconds, with silence in front of a shorter one.
    fn look(&self, sound: &[f32]) -> Vec<f32> {
        let all = SECONDS * HEARS;
        let sound = &sound[sound.len().saturating_sub(all)..];
        let mut samples = vec![0.0; all - sound.len()];
        samples.extend_from_slice(sound);
        let mean = samples.iter().sum::<f32>() / all as f32;
        let spread = (samples.iter().map(|sample| (sample - mean).powi(2)).sum::<f32>() / all as f32 + 1e-7).sqrt();
        // Each column is in the middle of its window, so the ends are mirrored.
        let at = |place: isize| {
            let last = all as isize - 1;
            let place = if place < 0 { -place } else { place };
            let place = if place > last { 2 * last - place } else { place };
            (samples[place as usize] - mean) / spread
        };
        let mut out = vec![0.0; MELS * COLUMNS];
        let mut buffer = vec![Complex::default(); FFT];
        for column in 0..COLUMNS {
            let from = (column * HOP) as isize - (FFT / 2) as isize;
            for (place, slot) in buffer.iter_mut().enumerate() {
                *slot = Complex::new(at(from + place as isize) * self.window[place], 0.0);
            }
            self.fft.process(&mut buffer);
            for (mel, filter) in self.filters.iter().enumerate() {
                let energy: f32 = filter.iter().map(|(bin, weight)| buffer[*bin].norm_sqr() * weight).sum();
                out[mel * COLUMNS + column] = energy.max(1e-10).log10();
            }
        }
        let loudest = out.iter().copied().fold(f32::MIN, f32::max);
        for value in &mut out {
            *value = (value.max(loudest - 8.0) + 4.0) / 4.0;
        }
        out
    }
}

/// Slaney's mel filters: the bins of each, with their weights.
fn filters() -> Vec<Vec<(usize, f32)>> {
    let step = 6.4_f32.ln() / 27.0;
    let to_mel = |hertz: f32| if hertz < 1000.0 { hertz * 3.0 / 200.0 } else { 15.0 + (hertz / 1000.0).ln() / step };
    let to_hertz = |mel: f32| if mel < 15.0 { mel * 200.0 / 3.0 } else { 1000.0 * ((mel - 15.0) * step).exp() };
    let highest = to_mel(HEARS as f32 / 2.0);
    let edges: Vec<f32> = (0..MELS + 2).map(|at| to_hertz(highest * at as f32 / (MELS + 1) as f32)).collect();
    edges
        .windows(3)
        .map(|edge| {
            (0..=FFT / 2)
                .filter_map(|bin| {
                    let hertz = (bin * HEARS) as f32 / FFT as f32;
                    let rises = (hertz - edge[0]) / (edge[1] - edge[0]);
                    let falls = (edge[2] - hertz) / (edge[2] - edge[1]);
                    let weight = rises.min(falls) * 2.0 / (edge[2] - edge[0]);
                    (weight > 0.0).then_some((bin, weight))
                })
                .collect()
        })
        .collect()
}
