//! Pure-Rust real-time analog Voice Inversion & Split-Band Voice Inversion descrambler,
//! inspired by Oona Räisänen's (`windytan` / `OH2EIQ`) MIT-licensed `deinvert` architecture:
//! - Kaiser-windowed sinc linear-phase FIR pre- and post-filters (`Q0` raw mix .. `Q3` 80 dB)
//!   with symmetric half-tap folding and double-buffered ring history (zero inner-loop modulo).
//! - Simple single-carrier frequency inversion (`f -> f_carrier - f`) and dual-branch
//!   length-matched **Split-Band** inversion (`[0, f_split]` around `f_split` +
//!   `[f_split, f_carrier]` around `f_split + f_carrier`).
//! - All 8 Selectone ST-20B hardware carrier presets (`2632`–`3729 Hz`), common PMR/Marine/Land
//!   carriers (`3100`, `3300`, `3400`, `4096 Hz`), plus arbitrary `1 Hz` custom tuning.
//! - Sub-audible moving-average DC remover (`quality * sr * 2 ms`) and optional 4th-order
//!   Butterworth CTCSS high-pass (`280 Hz`) so `67–254.1 Hz` CTCSS tones do not invert into
//!   high-pitched heterodyne whistles.

use std::f64::consts::{PI, TAU};

use serde::{Deserialize, Serialize};

const MAX_KAISER_TAPS: usize = 2047;

fn default_true() -> bool {
    true
}

fn default_carrier_hz() -> f32 {
    2632.0
}

fn default_split_hz() -> f32 {
    1200.0
}

/// Built-in inversion carrier presets (Selectone ST-20B channels 1–8 from `windytan/deinvert`
/// `-p 1..8`, common European PMR446 / marine / land-mobile carriers, or custom Hz).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DeinvertPreset {
    #[default]
    Selectone1, // 2632 Hz (deinvert -p 1 default)
    Selectone2, // 2718 Hz (deinvert -p 2)
    Selectone3, // 2868 Hz (deinvert -p 3)
    Selectone4, // 3023 Hz (deinvert -p 4)
    Selectone5, // 3196 Hz (deinvert -p 5)
    Selectone6, // 3339 Hz (deinvert -p 6)
    Selectone7, // 3495 Hz (deinvert -p 7)
    Selectone8, // 3729 Hz (deinvert -p 8)
    Land3100,   // 3100 Hz (Midian / VHF land-mobile)
    Pmr3300,    // 3300 Hz (PMR446 / marine voice scramblers)
    Euro3400,   // 3400 Hz (Kenwood / European UHF scramblers)
    Crystal4096, // 4096 Hz (4.096 MHz / 1000 crystal divider scramblers)
    Custom,
}

impl DeinvertPreset {
    pub const ALL: [DeinvertPreset; 13] = [
        DeinvertPreset::Selectone1,
        DeinvertPreset::Selectone2,
        DeinvertPreset::Selectone3,
        DeinvertPreset::Selectone4,
        DeinvertPreset::Selectone5,
        DeinvertPreset::Selectone6,
        DeinvertPreset::Selectone7,
        DeinvertPreset::Selectone8,
        DeinvertPreset::Land3100,
        DeinvertPreset::Pmr3300,
        DeinvertPreset::Euro3400,
        DeinvertPreset::Crystal4096,
        DeinvertPreset::Custom,
    ];

    pub fn carrier_hz(self) -> Option<f32> {
        match self {
            DeinvertPreset::Selectone1 => Some(2632.0),
            DeinvertPreset::Selectone2 => Some(2718.0),
            DeinvertPreset::Selectone3 => Some(2868.0),
            DeinvertPreset::Selectone4 => Some(3023.0),
            DeinvertPreset::Selectone5 => Some(3196.0),
            DeinvertPreset::Selectone6 => Some(3339.0),
            DeinvertPreset::Selectone7 => Some(3495.0),
            DeinvertPreset::Selectone8 => Some(3729.0),
            DeinvertPreset::Land3100 => Some(3100.0),
            DeinvertPreset::Pmr3300 => Some(3300.0),
            DeinvertPreset::Euro3400 => Some(3400.0),
            DeinvertPreset::Crystal4096 => Some(4096.0),
            DeinvertPreset::Custom => None,
        }
    }

    pub fn from_carrier_hz(hz: f32) -> Self {
        if !hz.is_finite() {
            return DeinvertPreset::Custom;
        }
        for p in Self::ALL {
            if let Some(f) = p.carrier_hz() {
                if (hz - f).abs() < 0.5 {
                    return p;
                }
            }
        }
        DeinvertPreset::Custom
    }

    pub fn label(self) -> &'static str {
        match self {
            DeinvertPreset::Selectone1 => "P1: 2632 Hz (Selectone ST-20B)",
            DeinvertPreset::Selectone2 => "P2: 2718 Hz (Selectone ST-20B)",
            DeinvertPreset::Selectone3 => "P3: 2868 Hz (Selectone ST-20B)",
            DeinvertPreset::Selectone4 => "P4: 3023 Hz (Selectone ST-20B)",
            DeinvertPreset::Selectone5 => "P5: 3196 Hz (Selectone ST-20B)",
            DeinvertPreset::Selectone6 => "P6: 3339 Hz (Selectone ST-20B)",
            DeinvertPreset::Selectone7 => "P7: 3495 Hz (Selectone ST-20B)",
            DeinvertPreset::Selectone8 => "P8: 3729 Hz (Selectone ST-20B)",
            DeinvertPreset::Land3100 => "3100 Hz (VHF Land Mobile)",
            DeinvertPreset::Pmr3300 => "3300 Hz (PMR446 / Marine)",
            DeinvertPreset::Euro3400 => "3400 Hz (Euro UHF / Kenwood)",
            DeinvertPreset::Crystal4096 => "4096 Hz (4.096M Crystal)",
            DeinvertPreset::Custom => "Custom Frequency",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            DeinvertPreset::Selectone1 => "P1 (2632 Hz)",
            DeinvertPreset::Selectone2 => "P2 (2718 Hz)",
            DeinvertPreset::Selectone3 => "P3 (2868 Hz)",
            DeinvertPreset::Selectone4 => "P4 (3023 Hz)",
            DeinvertPreset::Selectone5 => "P5 (3196 Hz)",
            DeinvertPreset::Selectone6 => "P6 (3339 Hz)",
            DeinvertPreset::Selectone7 => "P7 (3495 Hz)",
            DeinvertPreset::Selectone8 => "P8 (3729 Hz)",
            DeinvertPreset::Land3100 => "3100 Hz",
            DeinvertPreset::Pmr3300 => "3300 Hz",
            DeinvertPreset::Euro3400 => "3400 Hz",
            DeinvertPreset::Crystal4096 => "4096 Hz",
            DeinvertPreset::Custom => "Custom",
        }
    }
}

/// Filter steepness & stopband rejection level (`-q 0..3` in `windytan/deinvert`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DeinvertQuality {
    /// `-q 0` / `-n`: unfiltered cosine carrier ring-modulator (lowest CPU, audible upper sideband).
    Q0Raw = 0,
    /// `-q 1`: `0.6 ms` Kaiser FIR (`60 dB` stopband).
    Q1Fast = 1,
    /// `-q 2`: `2.4 ms` Kaiser FIR (`60 dB` stopband — `deinvert` default).
    #[default]
    Q2Standard = 2,
    /// `-q 3`: `6.4 ms` Kaiser FIR (`80 dB` stopband — sharpest split-band selectivity).
    Q3High = 3,
}

impl DeinvertQuality {
    pub const ALL: [DeinvertQuality; 4] = [
        DeinvertQuality::Q0Raw,
        DeinvertQuality::Q1Fast,
        DeinvertQuality::Q2Standard,
        DeinvertQuality::Q3High,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn short_label(self) -> &'static str {
        match self {
            DeinvertQuality::Q0Raw => "Q0",
            DeinvertQuality::Q1Fast => "Q1",
            DeinvertQuality::Q2Standard => "Q2",
            DeinvertQuality::Q3High => "Q3",
        }
    }

    pub fn hover_desc(self) -> &'static str {
        match self {
            DeinvertQuality::Q0Raw => "Q0 (-n): Unfiltered cosine carrier mix (fastest, no image rejection)",
            DeinvertQuality::Q1Fast => "Q1: Short 0.6 ms 60 dB Kaiser FIR pre/post filters (low CPU)",
            DeinvertQuality::Q2Standard => "Q2 (Default): 2.4 ms 60 dB Kaiser FIR pre/post filters",
            DeinvertQuality::Q3High => "Q3 (Best): 6.4 ms 80 dB steep Kaiser FIR filters (ideal for Split-Band)",
        }
    }

    fn filter_len_seconds(self) -> f64 {
        match self {
            DeinvertQuality::Q0Raw => 0.0,
            DeinvertQuality::Q1Fast => 0.0006,
            DeinvertQuality::Q2Standard => 0.0024,
            DeinvertQuality::Q3High => 0.0064,
        }
    }

    fn stopband_atten_db(self) -> f64 {
        match self {
            DeinvertQuality::Q0Raw | DeinvertQuality::Q1Fast | DeinvertQuality::Q2Standard => 60.0,
            DeinvertQuality::Q3High => 80.0,
        }
    }

    fn simple_gain(self) -> f32 {
        match self {
            DeinvertQuality::Q0Raw => 1.0,
            DeinvertQuality::Q1Fast => 1.4,
            DeinvertQuality::Q2Standard | DeinvertQuality::Q3High => 1.8,
        }
    }

    fn split_band_gain(self) -> f32 {
        match self {
            DeinvertQuality::Q0Raw => 0.5,
            DeinvertQuality::Q1Fast => 1.4,
            DeinvertQuality::Q2Standard | DeinvertQuality::Q3High => 1.8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceDeinvertConfig {
    pub enabled: bool,
    pub preset: DeinvertPreset,
    #[serde(default = "default_carrier_hz")]
    pub carrier_hz: f32,
    pub split_band: bool,
    #[serde(default = "default_split_hz")]
    pub split_hz: f32,
    pub quality: DeinvertQuality,
    /// Suppresses `< 280 Hz` CTCSS / DCS sub-audible tones before frequency inversion
    /// so they do not invert into continuous `2.3–3.5 kHz` heterodyne whistles.
    #[serde(default = "default_true")]
    pub ctcss_highpass: bool,
}

impl Default for VoiceDeinvertConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: DeinvertPreset::Selectone1,
            carrier_hz: 2632.0,
            split_band: false,
            split_hz: 1200.0,
            quality: DeinvertQuality::Q2Standard,
            ctcss_highpass: true,
        }
    }
}

impl VoiceDeinvertConfig {
    pub fn sanitize(&mut self) {
        if !self.carrier_hz.is_finite() {
            self.carrier_hz = 2632.0;
        }
        self.carrier_hz = self.carrier_hz.clamp(800.0, 5000.0);
        if let Some(p_hz) = self.preset.carrier_hz() {
            if (self.carrier_hz - p_hz).abs() >= 0.5 {
                self.preset = DeinvertPreset::from_carrier_hz(self.carrier_hz);
            }
        }
        if !self.split_hz.is_finite() {
            self.split_hz = 1200.0;
        }
        let max_split = (self.carrier_hz - 150.0).max(400.0);
        self.split_hz = self.split_hz.clamp(400.0, max_split);
    }

    pub fn badge_text(&self) -> String {
        if self.split_band {
            format!("SPLIT {:.0}/{:.0} Hz", self.split_hz, self.carrier_hz)
        } else {
            format!("{:.0} Hz", self.carrier_hz)
        }
    }
}

/// Zeroth-order modified Bessel function of the first kind `I_0(x)` via convergent power series.
#[inline]
fn bessel_i0(x: f64) -> f64 {
    let half_x = 0.5 * x;
    let x2_over_4 = half_x * half_x;
    let mut sum = 1.0f64;
    let mut term = 1.0f64;
    for k in 1..=30 {
        let kf = k as f64;
        term *= x2_over_4 / (kf * kf);
        sum += term;
        if term < sum * 1e-15 {
            break;
        }
    }
    sum
}

/// Standard Kaiser (1974) / `liquid-dsp` shape parameter `beta` from stopband attenuation `As` (dB).
#[inline]
fn kaiser_beta(atten_db: f64) -> f64 {
    if atten_db > 50.0 {
        0.1102 * (atten_db - 8.7)
    } else if atten_db >= 21.0 {
        0.5842 * (atten_db - 21.0).powf(0.4) + 0.07886 * (atten_db - 21.0)
    } else {
        0.0
    }
}

#[inline]
fn filter_length_in_samples(len_seconds: f64, sample_rate: f64) -> usize {
    if len_seconds <= 0.0 || !sample_rate.is_finite() || sample_rate <= 0.0 {
        return 1;
    }
    let half = (sample_rate * len_seconds).round().max(1.0) as usize;
    (2 * half + 1).min(MAX_KAISER_TAPS)
}

/// Symmetric odd-length linear-phase Kaiser-windowed sinc low-pass FIR filter.
/// Uses double-buffered ring history and symmetric pair folding (`(x[k] + x[N-1-k]) * h[k]`).
#[derive(Debug, Clone)]
struct KaiserLowPassFir {
    num_taps: usize,
    half_taps: Vec<f32>,
    center_tap: f32,
    history: Vec<f32>,
    write_pos: usize,
}

impl Default for KaiserLowPassFir {
    fn default() -> Self {
        Self {
            num_taps: 1,
            half_taps: Vec::new(),
            center_tap: 1.0,
            history: vec![0.0; 2],
            write_pos: 0,
        }
    }
}

impl KaiserLowPassFir {
    fn configure(&mut self, num_taps: usize, fc_norm: f64, atten_db: f64) {
        let ntaps = (num_taps | 1).clamp(1, MAX_KAISER_TAPS);
        if ntaps == 1 {
            self.num_taps = 1;
            self.half_taps.clear();
            self.center_tap = 1.0;
            self.history.clear();
            self.history.resize(2, 0.0);
            self.write_pos = 0;
            return;
        }

        let fc = if fc_norm.is_finite() {
            fc_norm.clamp(0.001, 0.495)
        } else {
            0.1
        };
        let beta = kaiser_beta(atten_db);
        let inv_i0_beta = 1.0 / bessel_i0(beta);
        let mid = (ntaps - 1) as f64 * 0.5;

        let mut full = vec![0.0f64; ntaps];
        let mut dc_sum = 0.0f64;
        for (i, slot) in full.iter_mut().enumerate() {
            let n = i as f64 - mid;
            let sinc_val = if n.abs() < 1e-9 {
                1.0
            } else {
                let arg = 2.0 * PI * fc * n;
                arg.sin() / arg
            };
            let r = (n / mid).clamp(-1.0, 1.0);
            let win = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) * inv_i0_beta;
            let h = 2.0 * fc * sinc_val * win;
            *slot = h;
            dc_sum += h;
        }

        let norm = if dc_sum.abs() > 1e-9 { 1.0 / dc_sum } else { 1.0 };
        let half = ntaps / 2;
        self.half_taps.clear();
        self.half_taps.reserve(half);
        for item in full.iter().take(half) {
            self.half_taps.push((item * norm) as f32);
        }
        self.center_tap = (full[half] * norm) as f32;
        self.num_taps = ntaps;
        if self.history.len() != ntaps * 2 {
            self.history.clear();
            self.history.resize(ntaps * 2, 0.0);
            self.write_pos = 0;
        }
    }

    fn reset(&mut self) {
        self.history.fill(0.0);
        self.write_pos = 0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let s = if x.is_finite() { x } else { 0.0 };
        let ntaps = self.num_taps;
        if ntaps <= 1 {
            return s;
        }

        self.history[self.write_pos] = s;
        self.history[self.write_pos + ntaps] = s;
        self.write_pos += 1;
        if self.write_pos >= ntaps {
            self.write_pos = 0;
        }

        let slice = &self.history[self.write_pos..self.write_pos + ntaps];
        let half = self.half_taps.len();
        let mut acc = slice[half] * self.center_tap;
        for k in 0..half {
            acc += (slice[k] + slice[ntaps - 1 - k]) * self.half_taps[k];
        }
        acc
    }
}

/// $O(1)$ `f64`-accumulated sliding-window DC & sub-audible remover matching `deinvert::DCRemover`.
#[derive(Debug, Clone, Default)]
struct MovingDcRemover {
    buf: Vec<f32>,
    index: usize,
    filled: bool,
    sum: f64,
    drift_counter: u32,
}

impl MovingDcRemover {
    fn configure(&mut self, length: usize) {
        let clamped = length.min(4096);
        if self.buf.len() == clamped {
            return;
        }
        self.buf.clear();
        self.buf.resize(clamped, 0.0);
        self.index = 0;
        self.filled = false;
        self.sum = 0.0;
        self.drift_counter = 0;
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.index = 0;
        self.filled = false;
        self.sum = 0.0;
        self.drift_counter = 0;
    }

    #[inline]
    fn process(&mut self, sample: f32) -> f32 {
        let x = if sample.is_finite() { sample } else { 0.0 };
        let len = self.buf.len();
        if len == 0 {
            return x;
        }

        let old = self.buf[self.index] as f64;
        self.buf[self.index] = x;
        self.sum += (x as f64) - old;
        self.index += 1;
        if self.index >= len {
            self.index = 0;
            self.filled = true;
        }

        self.drift_counter = self.drift_counter.wrapping_add(1);
        if (self.drift_counter & 0x0FFF) == 0 || !self.sum.is_finite() {
            let active_n = if self.filled { len } else { self.index };
            self.sum = self.buf[..active_n].iter().map(|&v| v as f64).sum();
        }

        let denom = if self.filled {
            len as f64
        } else {
            self.index.max(1) as f64
        };
        (x as f64 - (self.sum / denom)) as f32
    }
}

/// 2nd-order Butterworth high-pass biquad stage (`Q = 1/sqrt(2)`), cascaded twice for 24 dB/oct CTCSS rejection.
#[derive(Debug, Clone)]
struct BiquadHighPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for BiquadHighPass {
    fn default() -> Self {
        let mut h = Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        };
        h.configure(48_000.0, 280.0, std::f64::consts::FRAC_1_SQRT_2);
        h
    }
}

impl BiquadHighPass {
    fn configure(&mut self, sample_rate: f64, cutoff_hz: f64, q: f64) {
        let sr = sample_rate.max(4_000.0);
        let fc = cutoff_hz.clamp(20.0, 0.42 * sr);
        let w0 = TAU * fc / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        let half_one_plus_cos = 0.5 * (1.0 + cos_w0);

        self.b0 = (half_one_plus_cos / a0) as f32;
        self.b1 = (-(1.0 + cos_w0) / a0) as f32;
        self.b2 = (half_one_plus_cos / a0) as f32;
        self.a1 = ((-2.0 * cos_w0) / a0) as f32;
        self.a2 = ((1.0 - alpha) / a0) as f32;
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let s = if x.is_finite() { x } else { 0.0 };
        let y = self.b0 * s + self.z1;
        let next_z1 = self.b1 * s - self.a1 * y + self.z2;
        let next_z2 = self.b2 * s - self.a2 * y;
        if !y.is_finite() || !next_z1.is_finite() || !next_z2.is_finite() {
            self.reset();
            return 0.0;
        }
        self.z1 = next_z1;
        self.z2 = next_z2;
        y
    }
}

/// Single frequency-inversion branch (`prefilter -> cos(2*pi*f_shift*t) -> postfilter`),
/// matching `deinvert::Inverter`.
#[derive(Debug, Clone, Default)]
struct SubBandInverter {
    prefilter: KaiserLowPassFir,
    postfilter: KaiserLowPassFir,
    phase: f64,
    phase_inc: f64,
    do_filter: bool,
}

impl SubBandInverter {
    fn configure(
        &mut self,
        freq_prefilter_hz: f64,
        freq_shift_hz: f64,
        freq_postfilter_hz: f64,
        sample_rate: f64,
        quality: DeinvertQuality,
    ) {
        let sr = sample_rate.max(4_000.0);
        self.do_filter = quality != DeinvertQuality::Q0Raw;
        self.phase_inc = TAU * (freq_shift_hz.clamp(0.0, 0.96 * sr) / sr);
        if !self.phase.is_finite() {
            self.phase = 0.0;
        }

        if self.do_filter {
            let ntaps = filter_length_in_samples(quality.filter_len_seconds(), sr);
            let atten = quality.stopband_atten_db();
            self.prefilter
                .configure(ntaps, freq_prefilter_hz / sr, atten);
            self.postfilter
                .configure(ntaps, freq_postfilter_hz / sr, atten);
        } else {
            self.prefilter.configure(1, 0.25, 60.0);
            self.postfilter.configure(1, 0.25, 60.0);
        }
    }

    fn reset(&mut self) {
        self.prefilter.reset();
        self.postfilter.reset();
        self.phase = 0.0;
    }

    #[inline]
    fn step(&mut self, insample: f32) -> f32 {
        self.phase += self.phase_inc;
        if self.phase >= TAU {
            self.phase = self.phase.rem_euclid(TAU);
        }
        let osc = self.phase.cos() as f32;
        if self.do_filter {
            let pre = self.prefilter.process(insample);
            self.postfilter.process(pre * osc)
        } else {
            (if insample.is_finite() { insample } else { 0.0 }) * osc
        }
    }
}

/// Complete real-time voice inversion & split-band voice inversion descrambler.
#[derive(Debug, Clone)]
pub struct VoiceDeinverter {
    dc_remover: MovingDcRemover,
    ctcss_hp1: BiquadHighPass,
    ctcss_hp2: BiquadHighPass,
    inv_primary: SubBandInverter,
    inv_secondary: SubBandInverter,
    configured_sr: f32,
    configured_carrier_hz: f32,
    configured_split_hz: f32,
    configured_split_band: bool,
    configured_quality: DeinvertQuality,
}

impl Default for VoiceDeinverter {
    fn default() -> Self {
        Self {
            dc_remover: MovingDcRemover::default(),
            ctcss_hp1: BiquadHighPass::default(),
            ctcss_hp2: BiquadHighPass::default(),
            inv_primary: SubBandInverter::default(),
            inv_secondary: SubBandInverter::default(),
            configured_sr: 0.0,
            configured_carrier_hz: 0.0,
            configured_split_hz: 0.0,
            configured_split_band: false,
            configured_quality: DeinvertQuality::Q2Standard,
        }
    }
}

impl VoiceDeinverter {
    pub fn reset(&mut self) {
        self.dc_remover.reset();
        self.ctcss_hp1.reset();
        self.ctcss_hp2.reset();
        self.inv_primary.reset();
        self.inv_secondary.reset();
    }

    fn ensure_configured(&mut self, cfg: &VoiceDeinvertConfig, sample_rate: f32) {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 192_000.0)
        } else {
            48_000.0
        };
        let max_carrier = (0.45 * sr).clamp(800.0, 6_000.0);
        let carrier = if cfg.carrier_hz.is_finite() {
            cfg.carrier_hz.clamp(800.0, max_carrier)
        } else {
            2632.0f32.min(max_carrier)
        };
        let max_split = (carrier - 150.0).max(350.0);
        let split = if cfg.split_hz.is_finite() {
            cfg.split_hz.clamp(350.0, max_split)
        } else {
            1200.0f32.min(max_split)
        };

        let needs_reconfig = (self.configured_sr - sr).abs() > 1.0
            || (self.configured_carrier_hz - carrier).abs() > 0.25
            || (cfg.split_band && (self.configured_split_hz - split).abs() > 0.25)
            || self.configured_split_band != cfg.split_band
            || self.configured_quality != cfg.quality;

        if !needs_reconfig {
            return;
        }

        let sr64 = sr as f64;
        let dc_len = ((cfg.quality.index() as f64) * sr64 * 0.002) as usize;
        self.dc_remover.configure(dc_len);

        // 4th-order Butterworth high-pass at 280 Hz (Q1 = 0.54119610, Q2 = 1.30656296)
        self.ctcss_hp1.configure(sr64, 280.0, 0.541_196_10);
        self.ctcss_hp2.configure(sr64, 280.0, 1.306_562_96);

        let f_hi = carrier as f64;
        let f_lo = split as f64;
        if cfg.split_band && f_lo < f_hi {
            self.inv_primary
                .configure(f_lo, f_lo, f_lo, sr64, cfg.quality);
            self.inv_secondary
                .configure(f_hi, f_lo + f_hi, f_hi, sr64, cfg.quality);
        } else {
            self.inv_primary
                .configure(f_hi, f_hi, f_hi, sr64, cfg.quality);
            self.inv_secondary
                .configure(f_hi, 0.0, f_hi, sr64, DeinvertQuality::Q0Raw);
        }

        self.configured_sr = sr;
        self.configured_carrier_hz = carrier;
        self.configured_split_hz = split;
        self.configured_split_band = cfg.split_band;
        self.configured_quality = cfg.quality;
    }

    /// Processes stereo audio buffers in-place when voice de-inversion is enabled.
    /// Analog voice modes (`NFM`, `AM`, `USB`, `LSB`) carry identical `L == R` speech, so
    /// when `left` and `right` carry mono speech we compute the FIR chain once per sample.
    pub fn process_stereo_in_place(
        &mut self,
        cfg: &VoiceDeinvertConfig,
        sample_rate: f32,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        if !cfg.enabled {
            return;
        }
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        self.ensure_configured(cfg, sample_rate);

        let is_split = cfg.split_band && self.configured_split_hz < self.configured_carrier_hz;
        let gain = if is_split {
            cfg.quality.split_band_gain()
        } else {
            cfg.quality.simple_gain()
        };

        for i in 0..n {
            let mono_in = 0.5 * (left[i] + right[i]);
            let mut x = self.dc_remover.process(mono_in);
            if cfg.ctcss_highpass {
                x = self.ctcss_hp2.process(self.ctcss_hp1.process(x));
            }
            let y = if is_split {
                gain * (self.inv_primary.step(x) + self.inv_secondary.step(x))
            } else {
                gain * self.inv_primary.step(x)
            };
            let clean = if y.is_finite() {
                y.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            left[i] = clean;
            right[i] = clean;
        }
    }

    /// Synthesizes a 0.9-second scrambled harmonic voice-formant sequence at `48 kHz`
    /// using the active `VoiceDeinvertConfig`, then descrambles it through `self` so the user
    /// can verify both Simple and Split-Band de-inversion directly over WebAudio.
    pub fn run_self_test_burst(&mut self, cfg: &VoiceDeinvertConfig) -> Vec<f32> {
        const SR: f32 = 48_000.0;
        const TOTAL: usize = 43_200; // 0.90 s @ 48 kHz

        let mut active_cfg = cfg.clone();
        active_cfg.enabled = true;
        active_cfg.sanitize();

        // 1. Generate clean speech-band harmonic triad sequence (440 -> 554.37 -> 659.25 Hz + 2nd/3rd harmonics)
        let mut orig = vec![0.0f32; TOTAL];
        let notes = [440.0f64, 554.365, 659.255];
        let seg = TOTAL / notes.len();
        for (idx, slot) in orig.iter_mut().enumerate() {
            let note_i = (idx / seg).min(notes.len() - 1);
            let local_i = idx % seg;
            let f0 = notes[note_i];
            let t = idx as f64 / (SR as f64);
            // Smooth raised-cosine attack/decay envelope per syllable
            let env = if local_i < 960 {
                0.5 * (1.0 - (PI * local_i as f64 / 960.0).cos())
            } else if local_i > seg - 960 {
                0.5 * (1.0 - (PI * (seg - local_i) as f64 / 960.0).cos())
            } else {
                1.0
            };
            let s = 0.34 * (TAU * f0 * t).sin()
                + 0.18 * (TAU * (2.0 * f0) * t).sin()
                + 0.09 * (TAU * (3.0 * f0) * t).sin();
            *slot = (env * s) as f32;
        }

        // 2. Scramble with an independent hardware-equivalent inverter (plus a 123.0 Hz CTCSS subtone!)
        let mut tx_scrambler = VoiceDeinverter::default();
        let mut tx_cfg = active_cfg.clone();
        tx_cfg.ctcss_highpass = false;
        let mut scrambled_l = orig.clone();
        let mut scrambled_r = orig;
        tx_scrambler.process_stereo_in_place(&tx_cfg, SR, &mut scrambled_l, &mut scrambled_r);
        for (i, s) in scrambled_l.iter_mut().enumerate() {
            let ctcss = 0.15 * (TAU * 123.0 * (i as f64 / SR as f64)).sin() as f32;
            *s += ctcss;
            scrambled_r[i] = *s;
        }

        // 3. Descramble through `self` using the user's live configuration
        self.reset();
        self.process_stereo_in_place(&active_cfg, SR, &mut scrambled_l, &mut scrambled_r);
        scrambled_l
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone_power_db(samples: &[f32], sample_rate: f64, target_hz: f64) -> f64 {
        let n = samples.len().max(1);
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        for (i, &x) in samples.iter().enumerate() {
            let w = 0.5 * (1.0 - (TAU * (i as f64) / ((n - 1).max(1) as f64)).cos());
            let ph = TAU * target_hz * (i as f64) / sample_rate;
            re += (x as f64) * w * ph.cos();
            im -= (x as f64) * w * ph.sin();
        }
        let mag = (re * re + im * im).sqrt() / (n as f64 * 0.25);
        20.0 * mag.max(1e-12).log10()
    }

    #[test]
    fn simple_voice_deinversion_maps_carrier_minus_freq_and_suppresses_ctcss_and_image() {
        const SR: f32 = 48_000.0;
        const N: usize = 16_384;
        let cfg = VoiceDeinvertConfig {
            enabled: true,
            preset: DeinvertPreset::Selectone1, // 2632 Hz
            carrier_hz: 2632.0,
            split_band: false,
            split_hz: 1200.0,
            quality: DeinvertQuality::Q3High,
            ctcss_highpass: true,
        };

        // Scrambled input:
        // - Original 700 Hz voice tone was inverted around 2632 Hz -> arrives at 1932 Hz
        // - Plus a strong 123.0 Hz CTCSS sub-audible tone (which without CTCSS HPF would invert to 2509 Hz!)
        let mut left = Vec::with_capacity(N);
        for i in 0..N {
            let t = i as f64 / (SR as f64);
            let s = 0.55 * (TAU * 1932.0 * t).sin() + 0.30 * (TAU * 123.0 * t).sin();
            left.push(s as f32);
        }
        let mut right = left.clone();

        let mut deinv = VoiceDeinverter::default();
        deinv.process_stereo_in_place(&cfg, SR, &mut left, &mut right);

        // Skip transient FIR warm-up
        let steady = &left[4096..];
        let p_target_700 = tone_power_db(steady, SR as f64, 700.0);
        let p_upper_image_4564 = tone_power_db(steady, SR as f64, 2632.0 + 1932.0);
        let p_inverted_ctcss_2509 = tone_power_db(steady, SR as f64, 2632.0 - 123.0);

        assert!(
            p_target_700 > -10.0,
            "Expected strong recovered 700 Hz tone, got {p_target_700:.1} dB"
        );
        assert!(
            p_target_700 - p_upper_image_4564 > 55.0,
            "Expected >55 dB Kaiser stopband rejection of 4564 Hz upper image, got {:.1} dB vs {:.1} dB",
            p_target_700,
            p_upper_image_4564
        );
        assert!(
            p_target_700 - p_inverted_ctcss_2509 > 26.0,
            "Expected CTCSS high-pass to suppress inverted 2509 Hz whistle by >26 dB, got {:.1} dB vs {:.1} dB",
            p_target_700,
            p_inverted_ctcss_2509
        );
    }

    #[test]
    fn split_band_deinversion_round_trips_both_lower_and_upper_subbands() {
        const SR: f32 = 48_000.0;
        const N: usize = 20_480;
        let cfg = VoiceDeinvertConfig {
            enabled: true,
            preset: DeinvertPreset::Custom,
            carrier_hz: 3200.0,
            split_band: true,
            split_hz: 1300.0,
            quality: DeinvertQuality::Q3High,
            ctcss_highpass: false,
        };

        // Two original tones: 500 Hz in lower band [0..1300] and 2100 Hz in upper band [1300..3200].
        // Split-band scrambling maps:
        //   500 Hz  -> 1300 - 500 = 800 Hz
        //   2100 Hz -> (1300 + 3200) - 2100 = 2400 Hz
        let mut l = Vec::with_capacity(N);
        for i in 0..N {
            let t = i as f64 / (SR as f64);
            let s = 0.42 * (TAU * 500.0 * t).sin() + 0.42 * (TAU * 2100.0 * t).sin();
            l.push(s as f32);
        }
        let mut r = l.clone();

        // 1. Scramble
        let mut scrambler = VoiceDeinverter::default();
        scrambler.process_stereo_in_place(&cfg, SR, &mut l, &mut r);

        let mid_scrambled = &l[4096..14_336];
        assert!(
            tone_power_db(mid_scrambled, SR as f64, 800.0) > -14.0,
            "Lower band 500 Hz must scramble to 800 Hz"
        );
        assert!(
            tone_power_db(mid_scrambled, SR as f64, 2400.0) > -14.0,
            "Upper band 2100 Hz must scramble to 2400 Hz"
        );

        // 2. Descramble back
        let mut descrambler = VoiceDeinverter::default();
        descrambler.process_stereo_in_place(&cfg, SR, &mut l, &mut r);

        let recovered = &l[8192..];
        let p_500 = tone_power_db(recovered, SR as f64, 500.0);
        let p_2100 = tone_power_db(recovered, SR as f64, 2100.0);
        let p_leak_800 = tone_power_db(recovered, SR as f64, 800.0);
        let p_leak_2400 = tone_power_db(recovered, SR as f64, 2400.0);

        assert!(
            p_500 > -14.0 && p_2100 > -14.0,
            "Expected both 500 Hz ({p_500:.1} dB) and 2100 Hz ({p_2100:.1} dB) restored"
        );
        assert!(
            p_500 - p_leak_800 > 40.0 && p_2100 - p_leak_2400 > 40.0,
            "Scrambled images must be suppressed >40 dB (leak800={p_leak_800:.1}, leak2400={p_leak_2400:.1})"
        );
    }

    #[test]
    fn voice_deinverter_survives_nan_inf_and_extreme_configs_without_panic() {
        let mut cfg = VoiceDeinvertConfig {
            enabled: true,
            preset: DeinvertPreset::Custom,
            carrier_hz: f32::NAN,
            split_band: true,
            split_hz: f32::INFINITY,
            quality: DeinvertQuality::Q2Standard,
            ctcss_highpass: true,
        };
        cfg.sanitize();
        assert!(cfg.carrier_hz.is_finite() && cfg.split_hz < cfg.carrier_hz);

        let mut deinv = VoiceDeinverter::default();
        let mut l = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.5, -0.25, 0.1];
        let mut r = l.clone();
        deinv.process_stereo_in_place(&cfg, 8_000.0, &mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()));

        let burst = deinv.run_self_test_burst(&cfg);
        assert_eq!(burst.len(), 43_200);
        assert!(burst.iter().all(|v| v.is_finite()));
    }
}
