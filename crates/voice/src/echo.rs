//! Takes the app's own voice out of what the microphone hears, so that the app doesn't talk to itself. It is WebRTC's echo
//! canceller, which knows what was played and finds by itself how late and how changed it comes back.

use sonora::config::{EchoCanceller, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::talk::{HEARD_FRAME, HEARS, SPEAKS, SPOKEN_FRAME};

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
        let canceller = AudioProcessing::builder()
            .config(config)
            .capture_config(StreamConfig::new(HEARS as u32, 1))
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

    /// What the microphone heard, without what was played.
    pub fn clean(&mut self, heard: &[f32]) -> Vec<f32> {
        let mut clean = vec![0.0; HEARD_FRAME];
        // Only a first guess. It finds the real delay by itself.
        self.canceller.set_stream_delay_ms(60).expect("60 ms are allowed");
        self.canceller
            .process_capture_f32(&[heard], &mut [&mut clean])
            .expect("a frame of 10 ms with one channel is a format it knows");
        clean
    }
}

impl Default for Echo {
    fn default() -> Echo {
        Echo::new()
    }
}
