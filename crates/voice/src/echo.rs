//! Takes the app's own voice out of what the microphone hears, so that the app doesn't talk to itself. It is WebRTC's echo
//! canceller, which knows what was played and finds by itself how late and how changed it comes back.

use sonora::config::{EchoCanceller, EchoCanceller3Config, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::talk::{HEARD_FRAME, HEARS, SPEAKS, SPOKEN_FRAME};

/// How much more echo it lets through than in a phone call. There, muffling the one who talks over the other is better
/// than any echo. Here nobody listens to it, and the first syllable matters, because it stops the voice: with 1 a "Stop"
/// took up to 0.53 s to be noticed and with 3 up to 0.32 s, while a distorted echo came closer to counting as speech.
const TOLERANCE: f32 = 2.0;

pub struct Echo {
    canceller: AudioProcessing,
    unused: Vec<f32>,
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
        Echo { canceller, unused: vec![0.0; SPOKEN_FRAME] }
    }

    /// This goes to the speaker now.
    pub fn played(&mut self, sound: &[f32]) {
        self.canceller
            .process_render_f32(&[sound], &mut [&mut self.unused])
            .expect("a frame of 10 ms with one channel is a format it knows");
    }

    /// What the microphone heard at the speaker's rate, without what was played and at the rate of the models.
    pub fn clean(&mut self, heard: &[f32]) -> Vec<f32> {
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
