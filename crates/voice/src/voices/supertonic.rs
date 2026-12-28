//! Supertonic 3, after the example in its repository (MIT, see THIRD_PARTY_NOTICES.md): how long the sentence takes, what
//! it means, then noise that becomes speech in a few steps.

use std::fs;
use std::path::Path;

use ort::session::Session;
use ort::value::Tensor;
use rand::SeedableRng;
use rand::rngs::StdRng;
use serde::Deserialize;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use super::{Model, Out};
use crate::ears::Runtime;

/// More steps sound a little better and take longer.
const STEPS: usize = 8;
const PACE: f32 = 1.05;
/// It can't say more letters than this at once, and loses words before that.
const LONGEST: usize = 300;

pub struct Supertonic {
    duration: Session,
    text: Session,
    estimate: Session,
    vocoder: Session,
    /// The number of each letter.
    letters: Vec<i64>,
    settings: Settings,
    manner: Style,
    timing: Style,
    language: String,
}

#[derive(Deserialize)]
struct Settings {
    ae: Sound,
    ttl: Latent,
}

#[derive(Deserialize)]
struct Sound {
    sample_rate: usize,
    base_chunk_size: usize,
}

#[derive(Deserialize)]
struct Latent {
    chunk_compress_factor: usize,
    latent_dim: usize,
}

#[derive(Clone)]
struct Style {
    shape: [usize; 3],
    values: Vec<f32>,
}

impl Supertonic {
    pub fn load(runtime: &Runtime, model: &Path, style: &Path, language: &str) -> Result<Supertonic, String> {
        let threads = std::thread::available_parallelism().map_or(2, |all| all.get().min(8));
        let open = |name: &str| runtime.session(&model.join(name), threads);
        let style: Value = read(style)?;
        Ok(Supertonic {
            duration: open("duration_predictor.onnx")?,
            text: open("text_encoder.onnx")?,
            estimate: open("vector_estimator.onnx")?,
            vocoder: open("vocoder.onnx")?,
            letters: read(&model.join("unicode_indexer.json"))?,
            settings: read(&model.join("tts.json"))?,
            manner: Style::read(&style["style_ttl"])?,
            timing: Style::read(&style["style_dp"])?,
            language: language.to_owned(),
        })
    }

    fn make(&mut self, text: &str) -> ort::Result<Vec<f32>> {
        let ids: Vec<i64> =
            text.chars().map(|letter| self.letters.get(letter as usize).copied().unwrap_or(-1)).collect();
        let length = ids.len();
        let ids = Tensor::from_array(([1, length], ids))?;
        let text_mask = Tensor::from_array(([1, 1, length], vec![1.0_f32; length]))?;
        let manner = self.manner.tensor()?;
        let seconds = {
            let timing = self.timing.tensor()?;
            let out = self.duration.run(ort::inputs![
                "text_ids" => &ids,
                "style_dp" => &timing,
                "text_mask" => &text_mask,
            ])?;
            out["duration"].try_extract_tensor::<f32>()?.1[0] / PACE
        };
        let meaning = {
            let out = self.text.run(ort::inputs![
                "text_ids" => &ids,
                "style_ttl" => &manner,
                "text_mask" => &text_mask,
            ])?;
            let (shape, values) = out["text_emb"].try_extract_tensor::<f32>()?;
            Tensor::from_array((shape.to_vec(), values.to_vec()))?
        };

        let samples = (seconds * self.settings.ae.sample_rate as f32) as usize;
        let columns = samples.div_ceil(self.settings.ae.base_chunk_size * self.settings.ttl.chunk_compress_factor);
        let rows = self.settings.ttl.latent_dim * self.settings.ttl.chunk_compress_factor;
        let mut noise: Vec<f32> = normal(rows * columns);
        let mask = Tensor::from_array(([1, 1, columns], vec![1.0_f32; columns]))?;
        let steps = Tensor::from_array(([1], vec![STEPS as f32]))?;
        for step in 0..STEPS {
            let out = self.estimate.run(ort::inputs![
                "noisy_latent" => Tensor::from_array(([1, rows, columns], noise))?,
                "text_emb" => &meaning,
                "style_ttl" => &manner,
                "latent_mask" => &mask,
                "text_mask" => &text_mask,
                "current_step" => Tensor::from_array(([1], vec![step as f32]))?,
                "total_step" => &steps,
            ])?;
            noise = out["denoised_latent"].try_extract_tensor::<f32>()?.1.to_vec();
        }
        let out = self.vocoder.run(ort::inputs!["latent" => Tensor::from_array(([1, rows, columns], noise))?])?;
        let sound = out["wav_tts"].try_extract_tensor::<f32>()?.1;
        Ok(sound[..samples.min(sound.len())].to_vec())
    }
}

impl Style {
    fn read(value: &Value) -> Result<Style, String> {
        let shape: Vec<usize> =
            serde_json::from_value(value["dims"].clone()).map_err(|why| format!("The voice can't be read: {why}"))?;
        let data: Vec<Vec<Vec<f32>>> =
            serde_json::from_value(value["data"].clone()).map_err(|why| format!("The voice can't be read: {why}"))?;
        let values: Vec<f32> = data.into_iter().flatten().flatten().collect();
        let shape: [usize; 3] = shape.try_into().map_err(|_| "The voice has another shape than expected")?;
        if values.len() != shape.iter().product::<usize>() {
            return Err("The voice is incomplete".into());
        }
        Ok(Style { shape, values })
    }

    fn tensor(&self) -> ort::Result<Tensor<f32>> {
        Tensor::from_array((self.shape, self.values.clone()))
    }
}

impl Model for Supertonic {
    fn rate(&self) -> usize {
        self.settings.ae.sample_rate
    }

    fn speak(&mut self, text: &str, out: Out) -> Result<(), String> {
        for piece in pieces(text, LONGEST) {
            let text = prepare(piece, &self.language);
            let sound = self.make(&text).map_err(|why| format!("Supertonic couldn't speak: {why}"))?;
            if !out(&sound) {
                break;
            }
        }
        Ok(())
    }
}

/// The way the model reads text: accents apart from their letters, plain punctuation, and the language around it.
fn prepare(text: &str, language: &str) -> String {
    let mut plain: String = text
        .nfkd()
        .map(|letter| match letter {
            '–' | '‑' | '—' => '-',
            '“' | '”' | '„' => '"',
            '‘' | '’' | '´' | '`' => '\'',
            '[' | ']' | '|' | '/' | '#' | '_' | '\\' => ' ',
            other => other,
        })
        .collect();
    plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if !plain.ends_with(['.', '!', '?', ';', ':', ',', '\'', '"', ')', '…']) {
        plain.push('.');
    }
    format!("<{language}>{plain}</{language}>")
}

/// Parts that aren't longer than that, cut where one would take a breath, or else between words.
fn pieces(text: &str, longest: usize) -> Vec<&str> {
    let mut all = Vec::new();
    let mut rest = text.trim();
    while let Some((limit, _)) = rest.char_indices().nth(longest) {
        let begin = &rest[..limit];
        let breath = begin.rfind([',', ';', ':', '–']).filter(|at| *at > limit / 3);
        let at = breath.map(|at| at + begin[at..].chars().next().map_or(1, char::len_utf8));
        let at = at.or(begin.rfind(' ')).filter(|at| *at > 0).unwrap_or(limit);
        all.push(rest[..at].trim());
        rest = rest[at..].trim();
    }
    if !rest.is_empty() {
        all.push(rest);
    }
    all
}

fn normal(count: usize) -> Vec<f32> {
    // Always the same noise, so that a sentence sounds the same each time.
    let mut random = StdRng::seed_from_u64(1);
    (0..count)
        .map(|_| {
            let (a, b): (f32, f32) = (rand::Rng::random(&mut random), rand::Rng::random(&mut random));
            (-2.0 * (1.0 - a).ln()).sqrt() * (std::f32::consts::TAU * b).cos()
        })
        .collect()
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|why| format!("{} can't be read: {why}", path.display()))?;
    serde_json::from_str(&text).map_err(|why| format!("{} can't be read: {why}", path.display()))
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
}
