use num_complex::Complex32;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AgcMode {
    Off,
    Fast,
    #[default]
    Medium,
    Slow,
}

impl AgcMode {
    pub const ALL: [AgcMode; 4] = [AgcMode::Off, AgcMode::Fast, AgcMode::Medium, AgcMode::Slow];

    pub fn label(self) -> &'static str {
        match self {
            AgcMode::Off => "Off",
            AgcMode::Fast => "Fast",
            AgcMode::Medium => "Medium",
            AgcMode::Slow => "Slow",
        }
    }

    fn decay_time_secs(self) -> f32 {
        match self {
            AgcMode::Off => 0.1,
            AgcMode::Fast => 0.08,
            AgcMode::Medium => 0.35,
            AgcMode::Slow => 1.20,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AgcProcessor {
    envelope: f32,
    target_level: f32,
    max_gain: f32,
}

impl Default for AgcProcessor {
    fn default() -> Self {
        Self {
            envelope: 0.01,
            target_level: 0.42,
            max_gain: 1800.0, // ~65 dB max gain so empty noise floor does not explode
        }
    }
}

impl AgcProcessor {
    pub fn process_mono(&mut self, samples: &mut [f32], sample_rate: f32, mode: AgcMode) {
        if mode == AgcMode::Off {
            for x in samples.iter_mut() {
                *x = (*x * 2.5).tanh();
            }
            return;
        }

        let sr = sample_rate.max(1000.0);
        let attack_alpha = 1.0 - (-1.0 / (0.0025 * sr)).exp();
        let decay_alpha = 1.0 - (-1.0 / (mode.decay_time_secs() * sr)).exp();

        for x in samples.iter_mut() {
            let mag = x.abs();
            if mag > self.envelope {
                self.envelope += attack_alpha * (mag - self.envelope);
            } else {
                self.envelope += decay_alpha * (mag - self.envelope);
            }
            let gain = (self.target_level / self.envelope.max(1e-6)).clamp(0.05, self.max_gain);
            *x = (*x * gain).tanh();
        }
    }
}

/// Carrier/channel power squelch with hysteresis and click-free audio envelope ramp.
#[derive(Debug, Clone)]
pub struct SquelchProcessor {
    avg_power_db: f32,
    gate_open: bool,
    gain_ramp: f32,
}

impl Default for SquelchProcessor {
    fn default() -> Self {
        Self {
            avg_power_db: -90.0,
            gate_open: true,
            gain_ramp: 1.0,
        }
    }
}

impl SquelchProcessor {
    pub fn level_db(&self) -> f32 {
        self.avg_power_db
    }

    pub fn is_muted(&self) -> bool {
        !self.gate_open
    }

    pub fn evaluate_iq(&mut self, channel_iq: &[Complex32], enabled: bool, threshold_db: f32) {
        if !channel_iq.is_empty() {
            let mut sum_pwr = 0.0f32;
            for z in channel_iq {
                sum_pwr += z.re * z.re + z.im * z.im;
            }
            let mean_pwr = (sum_pwr / channel_iq.len() as f32).max(1e-13);
            let db = 10.0 * mean_pwr.log10();
            self.avg_power_db = self.avg_power_db * 0.78 + db * 0.22;
        }

        if !enabled {
            self.gate_open = true;
            return;
        }

        // 1.5 dB hysteresis prevents rapid chattering on weak signals
        if self.gate_open {
            if self.avg_power_db < threshold_db - 1.5 {
                self.gate_open = false;
            }
        } else if self.avg_power_db > threshold_db + 1.5 {
            self.gate_open = true;
        }
    }

    pub fn apply_stereo(&mut self, left: &mut [f32], right: &mut [f32], sample_rate: f32) {
        let target = if self.gate_open { 1.0f32 } else { 0.0f32 };
        let step = 1.0 / (0.005 * sample_rate.max(8000.0));
        let n = left.len().min(right.len());
        for i in 0..n {
            if self.gain_ramp < target {
                self.gain_ramp = (self.gain_ramp + step).min(1.0);
            } else if self.gain_ramp > target {
                self.gain_ramp = (self.gain_ramp - step).max(0.0);
            }
            left[i] *= self.gain_ramp;
            right[i] *= self.gain_ramp;
        }
    }
}
