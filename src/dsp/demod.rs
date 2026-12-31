use std::f32::consts::{PI, TAU};

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

use super::agc::{AgcMode, AgcProcessor, SquelchProcessor};
use super::deinvert::{VoiceDeinvertConfig, VoiceDeinverter};
use super::digital_voice::{DigitalVoiceDecoder, DmrSlotFilter, DvProtocolFilter};
use super::filters::{
    BiquadLowPass, ComplexBandpassFir, DcBlocker, DeemphasisFilter, FractionalStereoResampler,
};
use super::rds::{RdsCharset, RdsDecoder};

fn default_true_bool() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DemodMode {
    #[default]
    Wfm,
    Nfm,
    Am,
    Usb,
    Lsb,
    Cw,
    Raw,
    Dv,
}

impl DemodMode {
    pub const ALL: [DemodMode; 8] = [
        DemodMode::Wfm,
        DemodMode::Nfm,
        DemodMode::Am,
        DemodMode::Usb,
        DemodMode::Lsb,
        DemodMode::Cw,
        DemodMode::Raw,
        DemodMode::Dv,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DemodMode::Wfm => "WFM",
            DemodMode::Nfm => "NFM",
            DemodMode::Am => "AM",
            DemodMode::Usb => "USB",
            DemodMode::Lsb => "LSB",
            DemodMode::Cw => "CW",
            DemodMode::Raw => "RAW",
            DemodMode::Dv => "DV",
        }
    }

    pub fn default_bandwidth_hz(self) -> f32 {
        match self {
            DemodMode::Wfm => 200_000.0,
            DemodMode::Nfm | DemodMode::Dv => 12_500.0,
            DemodMode::Am => 10_000.0,
            DemodMode::Usb | DemodMode::Lsb => 2_800.0,
            DemodMode::Cw => 500.0,
            DemodMode::Raw => 48_000.0,
        }
    }

    pub fn bandwidth_limits_hz(self) -> (f32, f32) {
        match self {
            DemodMode::Wfm => (50_000.0, 300_000.0),
            DemodMode::Nfm => (4_000.0, 30_000.0),
            DemodMode::Dv => (5_000.0, 25_000.0),
            DemodMode::Am => (2_500.0, 25_000.0),
            DemodMode::Usb | DemodMode::Lsb => (500.0, 6_000.0),
            DemodMode::Cw => (50.0, 2_000.0),
            DemodMode::Raw => (2_000.0, 240_000.0),
        }
    }

    pub fn default_snap_hz(self) -> u64 {
        match self {
            DemodMode::Wfm => 100_000,
            DemodMode::Nfm => 12_500,
            DemodMode::Dv => 6_250,
            DemodMode::Am => 5_000,
            DemodMode::Usb | DemodMode::Lsb => 500,
            DemodMode::Cw => 100,
            DemodMode::Raw => 1_000,
        }
    }

    pub fn target_if_rate_hz(self) -> f32 {
        match self {
            DemodMode::Wfm => 240_000.0,
            DemodMode::Raw => 96_000.0,
            DemodMode::Nfm
            | DemodMode::Dv
            | DemodMode::Am
            | DemodMode::Usb
            | DemodMode::Lsb
            | DemodMode::Cw => 48_000.0,
        }
    }

    /// Passband offsets `(low_hz, high_hz)` relative to VFO carrier for spectrum drawing & filtering.
    pub fn passband_edges_hz(self, bw_hz: f32) -> (f32, f32) {
        let bw = bw_hz.max(50.0);
        match self {
            DemodMode::Usb => (80.0, bw),
            DemodMode::Lsb => (-bw, -80.0),
            _ => (-0.5 * bw, 0.5 * bw),
        }
    }

    /// Returns `true` for analog voice modes where frequency-inversion scramblers operate.
    pub fn supports_voice_deinvert(self) -> bool {
        matches!(
            self,
            DemodMode::Nfm | DemodMode::Am | DemodMode::Usb | DemodMode::Lsb
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DeemphasisMode {
    #[default]
    Eu50us,
    Us75us,
    None,
}

impl DeemphasisMode {
    pub const ALL: [DeemphasisMode; 3] = [
        DeemphasisMode::Eu50us,
        DeemphasisMode::Us75us,
        DeemphasisMode::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DeemphasisMode::Eu50us => "50 µs (EU)",
            DeemphasisMode::Us75us => "75 µs (US)",
            DeemphasisMode::None => "None",
        }
    }

    pub fn tau_seconds(self) -> f32 {
        match self {
            DeemphasisMode::Eu50us => 50e-6,
            DeemphasisMode::Us75us => 75e-6,
            DeemphasisMode::None => 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DemodConfig {
    pub mode: DemodMode,
    pub bandwidth_hz: f32,
    pub snap_interval_hz: u64,
    pub squelch_enabled: bool,
    pub squelch_db: f32,
    pub agc_mode: AgcMode,
    pub wfm_stereo: bool,
    pub deemphasis: DeemphasisMode,
    pub rds_charset: RdsCharset,
    pub nfm_deemphasis: bool,
    pub cw_tone_hz: f32,
    #[serde(default)]
    pub dv_protocol: DvProtocolFilter,
    #[serde(default)]
    pub dv_dmr_slot: DmrSlotFilter,
    #[serde(default)]
    pub dv_ams_analog_fallback: bool,
    #[serde(default = "default_true_bool")]
    pub dv_mute_encrypted: bool,
    #[serde(default)]
    pub deinvert: VoiceDeinvertConfig,
}

impl Default for DemodConfig {
    fn default() -> Self {
        Self {
            mode: DemodMode::Wfm,
            bandwidth_hz: 200_000.0,
            snap_interval_hz: 100_000,
            squelch_enabled: false,
            squelch_db: -65.0,
            agc_mode: AgcMode::Medium,
            wfm_stereo: true,
            deemphasis: DeemphasisMode::Eu50us,
            rds_charset: RdsCharset::Auto,
            nfm_deemphasis: true,
            cw_tone_hz: 700.0,
            dv_protocol: DvProtocolFilter::Auto,
            dv_dmr_slot: DmrSlotFilter::Auto,
            dv_ams_analog_fallback: false,
            dv_mute_encrypted: true,
            deinvert: VoiceDeinvertConfig::default(),
        }
    }
}

impl DemodConfig {
    pub fn deinvert_top_pill(&self) -> Option<String> {
        if self.mode.supports_voice_deinvert() && self.deinvert.enabled {
            Some(format!("DEINV {}", self.deinvert.badge_text()))
        } else {
            None
        }
    }
}

/// Coherent 19 kHz WFM stereo pilot PLL + 38 kHz L-R DSB-SC regenerator.
#[derive(Debug, Clone)]
struct WfmStereoPll {
    phase: f32,
    freq_rad: f32,
    center_freq_rad: f32,
    lock_accum: f32,
    configured_sr: f32,
}

impl Default for WfmStereoPll {
    fn default() -> Self {
        Self {
            phase: 0.0,
            freq_rad: 0.0,
            center_freq_rad: 0.0,
            lock_accum: 0.0,
            configured_sr: 0.0,
        }
    }
}

impl WfmStereoPll {
    fn configure(&mut self, sample_rate: f32) {
        if (self.configured_sr - sample_rate).abs() < 1.0 {
            return;
        }
        self.configured_sr = sample_rate;
        let w = TAU * 19_000.0 / sample_rate.max(48_000.0);
        self.center_freq_rad = w;
        self.freq_rad = w;
    }

    #[inline]
    fn step(&mut self, mpx: f32) -> (f32, bool) {
        let sin_p = self.phase.sin();
        let cos_p = self.phase.cos();

        // Phase detector + coherent lock detector
        let err = mpx * (-sin_p);
        let coherent = mpx * cos_p;
        self.lock_accum = self.lock_accum * 0.9992 + coherent * 0.0008;

        // 2nd-order loop filter (~50 Hz loop bandwidth)
        let kp = 0.012;
        let ki = 0.000045;
        let max_pull = 0.015;
        self.freq_rad = (self.freq_rad + ki * err)
            .clamp(self.center_freq_rad - max_pull, self.center_freq_rad + max_pull);
        self.phase += self.freq_rad + kp * err;
        if self.phase >= TAU {
            self.phase -= TAU;
        } else if self.phase < 0.0 {
            self.phase += TAU;
        }

        // 38 kHz subcarrier is sin(2 * pilot_phase) / cos(2 * pilot_phase)
        let carrier_38k = 2.0 * (2.0 * self.phase).cos();
        let locked = self.lock_accum > 0.012;
        (carrier_38k, locked)
    }
}

pub struct Demodulator {
    channel_fir: ComplexBandpassFir,
    prev_fm: Complex32,
    cw_bfo_phase: f32,
    dc_block: DcBlocker,
    deemph_l: DeemphasisFilter,
    deemph_r: DeemphasisFilter,
    lpf_sum: BiquadLowPass,
    lpf_diff: BiquadLowPass,
    stereo_pll: WfmStereoPll,
    pub agc: AgcProcessor,
    pub squelch: SquelchProcessor,
    resampler: FractionalStereoResampler,
    filtered_iq: Vec<Complex32>,
    if_left: Vec<f32>,
    if_right: Vec<f32>,
    pub stereo_pilot_locked: bool,
    pub rds: RdsDecoder,
    pub dv: DigitalVoiceDecoder,
    pub deinverter: VoiceDeinverter,
}

impl Default for Demodulator {
    fn default() -> Self {
        Self {
            channel_fir: ComplexBandpassFir::default(),
            prev_fm: Complex32::new(1.0, 0.0),
            cw_bfo_phase: 0.0,
            dc_block: DcBlocker::default(),
            deemph_l: DeemphasisFilter::default(),
            deemph_r: DeemphasisFilter::default(),
            lpf_sum: BiquadLowPass::new(240_000.0, 15_000.0),
            lpf_diff: BiquadLowPass::new(240_000.0, 15_000.0),
            stereo_pll: WfmStereoPll::default(),
            agc: AgcProcessor::default(),
            squelch: SquelchProcessor::default(),
            resampler: FractionalStereoResampler::default(),
            filtered_iq: Vec::new(),
            if_left: Vec::new(),
            if_right: Vec::new(),
            stereo_pilot_locked: false,
            rds: RdsDecoder::default(),
            dv: DigitalVoiceDecoder::default(),
            deinverter: VoiceDeinverter::default(),
        }
    }
}

impl Demodulator {
    pub fn process(
        &mut self,
        cfg: &DemodConfig,
        if_samples: &[Complex32],
        if_sample_rate: f32,
        audio_sample_rate: f32,
        out_left: &mut Vec<f32>,
        out_right: &mut Vec<f32>,
    ) {
        if if_samples.is_empty() {
            out_left.clear();
            out_right.clear();
            return;
        }

        let (lo, hi) = cfg.mode.passband_edges_hz(cfg.bandwidth_hz);
        let ntaps = match cfg.mode {
            DemodMode::Usb | DemodMode::Lsb | DemodMode::Cw => 95,
            _ => 63,
        };
        self.channel_fir.configure(if_sample_rate, lo, hi, ntaps);

        self.filtered_iq.clear();
        self.filtered_iq.reserve(if_samples.len());
        for &s in if_samples {
            self.filtered_iq.push(self.channel_fir.process_sample(s));
        }

        self.squelch
            .evaluate_iq(&self.filtered_iq, cfg.squelch_enabled, cfg.squelch_db);

        let n = self.filtered_iq.len();
        self.if_left.clear();
        self.if_right.clear();
        self.if_left.reserve(n);
        self.if_right.reserve(n);

        match cfg.mode {
            DemodMode::Wfm => {
                // Max deviation ~75 kHz -> normalize phase step to [-1, 1]
                let fm_gain = if_sample_rate / (2.0 * PI * 75_000.0);
                self.lpf_sum.configure(if_sample_rate, 15_000.0);
                self.lpf_diff.configure(if_sample_rate, 15_000.0);
                let tau = cfg.deemphasis.tau_seconds();
                self.deemph_l.configure(if_sample_rate, tau);
                self.deemph_r.configure(if_sample_rate, tau);
                self.stereo_pll.configure(if_sample_rate);
                self.rds.set_charset(cfg.rds_charset);
                self.rds.configure(if_sample_rate);

                let mut pilot_locked = false;
                for &z in &self.filtered_iq {
                    let prod = z * self.prev_fm.conj();
                    self.prev_fm = z;
                    let mpx = prod.im.atan2(prod.re) * fm_gain;

                    self.rds.process_mpx_sample(mpx);
                    let (carrier_38k, locked) = self.stereo_pll.step(mpx);
                    pilot_locked = locked;
                    let mono = self.lpf_sum.process(mpx);

                    let (l_raw, r_raw) = if cfg.wfm_stereo && locked {
                        let diff = self.lpf_diff.process(mpx * carrier_38k);
                        (mono + diff, mono - diff)
                    } else {
                        (mono, mono)
                    };

                    let l = self.deemph_l.process(l_raw) * 0.42;
                    let r = self.deemph_r.process(r_raw) * 0.42;
                    self.if_left.push(l.clamp(-1.0, 1.0));
                    self.if_right.push(r.clamp(-1.0, 1.0));
                }
                self.stereo_pilot_locked = pilot_locked;
            }
            DemodMode::Nfm => {
                self.stereo_pilot_locked = false;
                let dev = (0.4 * cfg.bandwidth_hz).clamp(2_000.0, 15_000.0);
                let fm_gain = if_sample_rate / (2.0 * PI * dev);
                let audio_lpf_hz = if cfg.deinvert.enabled && cfg.deinvert.carrier_hz.is_finite() {
                    (cfg.deinvert.carrier_hz + 350.0).clamp(3_600.0, 6_000.0)
                } else {
                    3_600.0
                };
                self.lpf_sum.configure(if_sample_rate, audio_lpf_hz);
                let tau = if cfg.nfm_deemphasis { 300e-6 } else { 0.0 };
                self.deemph_l.configure(if_sample_rate, tau);

                for &z in &self.filtered_iq {
                    let prod = z * self.prev_fm.conj();
                    self.prev_fm = z;
                    let disc = prod.im.atan2(prod.re) * fm_gain;
                    let audio = self.deemph_l.process(self.lpf_sum.process(disc));
                    let clean = (self.dc_block.process(audio) * 0.65).tanh();
                    self.if_left.push(clean);
                    self.if_right.push(clean);
                }
            }
            DemodMode::Am => {
                self.stereo_pilot_locked = false;
                self.lpf_sum
                    .configure(if_sample_rate, (0.48 * cfg.bandwidth_hz).clamp(1500.0, 12_000.0));
                for &z in &self.filtered_iq {
                    let env = (z.re * z.re + z.im * z.im).sqrt();
                    let ac = self.dc_block.process(env);
                    self.if_left.push(self.lpf_sum.process(ac));
                }
                self.agc
                    .process_mono(&mut self.if_left, if_sample_rate, cfg.agc_mode);
                self.if_right.extend_from_slice(&self.if_left);
            }
            DemodMode::Usb | DemodMode::Lsb => {
                self.stereo_pilot_locked = false;
                // Complex analytic bandpass filter already isolated [+80..+BW] or [-BW..-80],
                // so taking real part yields clean upright SSB audio directly!
                for &z in &self.filtered_iq {
                    self.if_left.push(self.dc_block.process(z.re));
                }
                self.agc
                    .process_mono(&mut self.if_left, if_sample_rate, cfg.agc_mode);
                self.if_right.extend_from_slice(&self.if_left);
            }
            DemodMode::Cw => {
                self.stereo_pilot_locked = false;
                let bfo_inc = TAU * cfg.cw_tone_hz.clamp(250.0, 1500.0) / if_sample_rate.max(8000.0);
                for &z in &self.filtered_iq {
                    let bfo = Complex32::new(self.cw_bfo_phase.cos(), self.cw_bfo_phase.sin());
                    self.cw_bfo_phase += bfo_inc;
                    if self.cw_bfo_phase >= TAU {
                        self.cw_bfo_phase -= TAU;
                    }
                    let beat = (z * bfo).re;
                    self.if_left.push(beat);
                }
                self.agc
                    .process_mono(&mut self.if_left, if_sample_rate, cfg.agc_mode);
                self.if_right.extend_from_slice(&self.if_left);
            }
            DemodMode::Raw => {
                self.stereo_pilot_locked = false;
                for &z in &self.filtered_iq {
                    self.if_left.push(z.re.clamp(-1.0, 1.0));
                    self.if_right.push(z.im.clamp(-1.0, 1.0));
                }
            }
            DemodMode::Dv => {
                self.stereo_pilot_locked = false;
                // Flat DC-coupled FM frequency discriminator in Hz (no de-emphasis before 4-FSK/GMSK slicer!)
                let hz_per_rad = if_sample_rate / TAU;
                let analog_fm_gain = 1.0 / 3_500.0;
                self.lpf_sum.configure(if_sample_rate, 3_400.0);
                self.deemph_l.configure(if_sample_rate, 300e-6);
                let squelch_open = !self.squelch.is_muted();

                for &z in &self.filtered_iq {
                    let prod = z * self.prev_fm.conj();
                    self.prev_fm = z;
                    let disc_hz = prod.im.atan2(prod.re) * hz_per_rad;
                    let analog_nfm = if cfg.dv_ams_analog_fallback {
                        let a = self
                            .deemph_l
                            .process(self.lpf_sum.process(disc_hz * analog_fm_gain));
                        (self.dc_block.process(a) * 0.65).tanh()
                    } else {
                        0.0
                    };
                    let voice = self.dv.process_if_sample(
                        disc_hz,
                        analog_nfm,
                        if_sample_rate,
                        cfg.dv_protocol,
                        cfg.dv_dmr_slot,
                        cfg.dv_ams_analog_fallback,
                        cfg.dv_mute_encrypted,
                        squelch_open,
                    );
                    self.if_left.push(voice);
                    self.if_right.push(voice);
                }
            }
        }

        self.resampler.process(
            if_sample_rate,
            audio_sample_rate,
            &self.if_left,
            &self.if_right,
            out_left,
            out_right,
        );
        if cfg.mode.supports_voice_deinvert() && cfg.deinvert.enabled {
            self.deinverter.process_stereo_in_place(
                &cfg.deinvert,
                audio_sample_rate,
                out_left,
                out_right,
            );
        }
        self.squelch
            .apply_stereo(out_left, out_right, audio_sample_rate);
    }
}
