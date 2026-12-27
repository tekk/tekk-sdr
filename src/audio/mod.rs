use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::hardware::js_bridge;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSettings {
    pub volume: f32,
    pub muted: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            volume: 0.75,
            muted: false,
        }
    }
}

pub struct AudioOutputEngine {
    pub settings: AudioSettings,
    interleaved_queue: VecDeque<f32>,
    flush_scratch: Vec<f32>,
    pub rms_left: f32,
    pub rms_right: f32,
    pub initialized: bool,
}

impl Default for AudioOutputEngine {
    fn default() -> Self {
        Self {
            settings: AudioSettings::default(),
            interleaved_queue: VecDeque::with_capacity(48_000),
            flush_scratch: Vec::with_capacity(4096),
            rms_left: 0.0,
            rms_right: 0.0,
            initialized: false,
        }
    }
}

impl AudioOutputEngine {
    pub fn sample_rate(&self) -> f32 {
        js_bridge::js_audio_sample_rate().max(8_000.0)
    }

    pub fn backend_status(&self) -> String {
        js_bridge::js_audio_state_label()
    }

    pub fn queue_mut(&mut self) -> &mut VecDeque<f32> {
        &mut self.interleaved_queue
    }

    pub fn ensure_started(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            if !self.initialized {
                self.initialized = true;
                wasm_bindgen_futures::spawn_local(async {
                    let _ = js_bridge::js_audio_init().await;
                });
            }
        }
    }

    /// Flushes queued stereo samples to the browser AudioWorklet/WebAudio output and updates VU meters.
    pub fn flush_to_browser(&mut self) {
        if self.interleaved_queue.is_empty() {
            self.rms_left *= 0.88;
            self.rms_right *= 0.88;
            return;
        }

        self.flush_scratch.clear();
        self.flush_scratch
            .extend(self.interleaved_queue.drain(..));

        let frames = self.flush_scratch.len() / 2;
        if frames > 0 {
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            for i in 0..frames {
                let l = self.flush_scratch[i * 2];
                let r = self.flush_scratch[i * 2 + 1];
                sum_l += l * l;
                sum_r += r * r;
            }
            let rl = (sum_l / frames as f32).sqrt();
            let rr = (sum_r / frames as f32).sqrt();
            self.rms_left = self.rms_left * 0.7 + rl * 0.3;
            self.rms_right = self.rms_right * 0.7 + rr * 0.3;
        }

        js_bridge::js_audio_push_interleaved(&self.flush_scratch);
    }
}
