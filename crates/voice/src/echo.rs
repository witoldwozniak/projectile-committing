//! Takes the app's own voice out of what the microphone hears, so that the app doesn't talk to itself. It is WebRTC's echo
//! canceller, which knows what was played and finds by itself how late and how changed it comes back.

use std::collections::VecDeque;

use sonora::config::{EchoCanceller, EchoCanceller3Config, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::talk::{HEARD_FRAME, HEARS, SPEAKS, SPOKEN_FRAME};

/// How much more echo it lets through than in a phone call. There, muffling the one who talks over the other is better
/// than any echo. Here nobody listens to it, and the first syllable matters, because it stops the voice: with 1 a "Stop"
/// took up to 0.53 s to be noticed and with 3 up to 0.32 s, while a distorted echo came closer to counting as speech.
const TOLERANCE: f32 = 2.0;

/// So many frames are kept to clean them again. Beyond that it knows the room for sure.
const KEPT: usize = 1000;
/// How often it goes through a recording to learn the room from it, and with how many frames before the part that is
/// wanted. Measured with 5 sentences said over the voice's first moments, at 3 places each: cleaned once, 8 of 15 were
/// understood word for word, and some lost their "don't". After one time of learning it was 12, and after three 13.
const LEARNS: usize = 3;
const BEFORE: usize = 100;

/// 10 ms at one of the two places, as they came.
enum Piece {
    Played(Vec<f32>),
    Heard(Vec<f32>),
}

pub struct Echo {
    canceller: AudioProcessing,
    unused: Vec<f32>,
    kept: VecDeque<Piece>,
}

impl Echo {
    pub fn new() -> Echo {
        let config = Config {
            echo_canceller: Some(EchoCanceller::default()),
            high_pass_filter: Some(HighPassFilter::default()),
            noise_suppression: Some(NoiseSuppression::default()),
            ..Config::default()
        };
        let mut tuning = EchoCanceller3Config::default();
        let normal = &mut tuning.suppressor.normal_tuning;
        for mask in [&mut normal.mask_lf, &mut normal.mask_hf] {
            mask.enr_transparent *= TOLERANCE;
            mask.enr_suppress *= TOLERANCE;
        }
        let canceller = AudioProcessing::builder()
            .config(config)
            .echo_canceller3_config(tuning)
            .capture_config(StreamConfig::new(SPEAKS as u32, 1))
            .render_config(StreamConfig::new(SPEAKS as u32, 1))
            .build();
        Echo { canceller, unused: vec![0.0; SPOKEN_FRAME], kept: VecDeque::new() }
    }

    /// This goes to the speaker now.
    pub fn played(&mut self, sound: &[f32]) {
        self.take_played(sound);
        self.keep(Piece::Played(sound.to_vec()));
    }

    /// What the microphone heard at the speaker's rate, without what was played and at the rate of the models.
    pub fn clean(&mut self, heard: &[f32]) -> Vec<f32> {
        self.keep(Piece::Heard(heard.to_vec()));
        self.take_heard(heard)
    }

    /// The last frames that were heard, cleaned once more. While it doesn't know the room, it takes whole words of the user
    /// away together with the voice, and afterwards it can tell them apart. There are fewer if so many weren't kept.
    pub fn clean_again(&self, frames: usize) -> Vec<f32> {
        let heard = |piece: &&Piece| matches!(piece, Piece::Heard(_));
        let there = self.kept.iter().filter(heard).count();
        let from = self.kept.len().saturating_sub(2 * (frames + BEFORE));
        let mut echo = Echo::new();
        let mut clean = Vec::new();
        for _ in 0..=LEARNS {
            clean.clear();
            for piece in self.kept.range(from..) {
                match piece {
                    Piece::Played(sound) => echo.take_played(sound),
                    Piece::Heard(sound) => clean.extend(echo.take_heard(sound)),
                }
            }
        }
        let wanted = frames.min(there) * HEARD_FRAME;
        clean.split_off(clean.len().saturating_sub(wanted))
    }

    fn keep(&mut self, piece: Piece) {
        self.kept.push_back(piece);
        // Half of them were played.
        if self.kept.len() > 2 * KEPT {
            self.kept.pop_front();
        }
    }

    fn take_played(&mut self, sound: &[f32]) {
        self.canceller
            .process_render_f32(&[sound], &mut [&mut self.unused])
            .expect("a frame of 10 ms with one channel is a format it knows");
    }

    fn take_heard(&mut self, heard: &[f32]) -> Vec<f32> {
        let mut clean = vec![0.0; HEARD_FRAME];
        // Only a first guess. It finds the real delay by itself.
        self.canceller.set_stream_delay_ms(100).expect("100 ms are allowed");
        self.canceller
            .process_capture_f32_with_config(
                &[heard],
                &StreamConfig::new(SPEAKS as u32, 1),
                &StreamConfig::new(HEARS as u32, 1),
                &mut [&mut clean],
            )
            .expect("a frame of 10 ms with one channel is a format it knows");
        clean
    }
}

impl Default for Echo {
    fn default() -> Echo {
        Echo::new()
    }
}
