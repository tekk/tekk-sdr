//! Pure-Rust port of `rtl_433`'s `pulse_detect.c`, `pulse_detect_fsk.c`, and `pulse_slicer.c`.
//!
//! Performs simultaneous adaptive OOK envelope pulse/gap extraction and 2-FSK instantaneous
//! frequency pulse extraction at ~250 kS/s, followed by `PPM`, `PWM`, `PCM` (RZ/NRZ),
//! `Manchester-Zerobit`, and `DMC` pulse slicing into `BitBuffer` rows.

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

use super::bitbuffer::BitBuffer;

pub const MAX_PULSES: usize = 1200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum IsmModFilter {
    #[default]
    OokAndFsk,
    OokOnly,
    FskOnly,
}

impl IsmModFilter {
    pub const ALL: [IsmModFilter; 3] = [
        IsmModFilter::OokAndFsk,
        IsmModFilter::OokOnly,
        IsmModFilter::FskOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            IsmModFilter::OokAndFsk => "OOK + FSK (Auto)",
            IsmModFilter::OokOnly => "OOK / ASK Only",
            IsmModFilter::FskOnly => "2-FSK Only",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModulationKind {
    OokPpm,
    OokPwm,
    OokPcm,
    OokManchesterZerobit,
    OokDmc,
    FskPcm,
    FskPwm,
    FskManchesterZerobit,
}

impl ModulationKind {
    pub fn is_fsk(self) -> bool {
        matches!(
            self,
            ModulationKind::FskPcm | ModulationKind::FskPwm | ModulationKind::FskManchesterZerobit
        )
    }

    pub fn short_tag(self) -> &'static str {
        if self.is_fsk() {
            "FSK"
        } else {
            "ASK"
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SlicerParams {
    pub modulation: ModulationKind,
    pub short_width_us: f32,
    pub long_width_us: f32,
    pub reset_limit_us: f32,
    pub gap_limit_us: f32,
    pub sync_width_us: f32,
    pub tolerance_us: f32,
}

#[derive(Debug, Clone)]
pub struct PulseData {
    pub is_fsk: bool,
    pub sample_rate: u32,
    pub pulse: Vec<i32>,
    pub gap: Vec<i32>,
    pub ook_low_est: f32,
    pub ook_high_est: f32,
    pub fsk_f1_hz: f32,
    pub fsk_f2_hz: f32,
}

impl PulseData {
    pub fn new(sample_rate: u32, is_fsk: bool) -> Self {
        Self {
            is_fsk,
            sample_rate,
            pulse: Vec::with_capacity(256),
            gap: Vec::with_capacity(256),
            ook_low_est: 1e-4,
            ook_high_est: 1e-3,
            fsk_f1_hz: 0.0,
            fsk_f2_hz: 0.0,
        }
    }

    pub fn clear(&mut self, sample_rate: u32, is_fsk: bool) {
        self.is_fsk = is_fsk;
        self.sample_rate = sample_rate;
        self.pulse.clear();
        self.gap.clear();
        self.fsk_f1_hz = 0.0;
        self.fsk_f2_hz = 0.0;
    }

    pub fn num_pulses(&self) -> usize {
        self.pulse.len().min(self.gap.len())
    }

    pub fn metrics_db(&self) -> (f32, f32, f32) {
        let rssi = 20.0 * self.ook_high_est.max(1e-6).log10();
        let noise = 20.0 * self.ook_low_est.max(1e-6).log10();
        let snr = (rssi - noise).max(0.0);
        (rssi, snr, noise)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OokState {
    Idle,
    Pulse,
    Gap,
}

#[derive(Debug, Clone)]
struct FskTracker {
    active_high: bool,
    initialized: bool,
    cur_len: i32,
    env_max: f32,
    env_min: f32,
    skip_samples: i32,
    pulses: Vec<i32>,
    gaps: Vec<i32>,
    pending_pulse: i32,
}

impl Default for FskTracker {
    fn default() -> Self {
        Self {
            active_high: false,
            initialized: false,
            cur_len: 0,
            env_max: -1.0,
            env_min: 1.0,
            skip_samples: 12,
            pulses: Vec::with_capacity(256),
            gaps: Vec::with_capacity(256),
            pending_pulse: 0,
        }
    }
}

impl FskTracker {
    fn reset(&mut self) {
        self.active_high = false;
        self.initialized = false;
        self.cur_len = 0;
        self.env_max = -1.0;
        self.env_min = 1.0;
        self.skip_samples = 8;
        self.pulses.clear();
        self.gaps.clear();
        self.pending_pulse = 0;
    }

    /// Min/max adaptive FSK discriminator matching `pulse_detect_fsk_minmax_hysteresis`.
    #[inline]
    fn step(&mut self, fm_norm: f32) {
        if self.skip_samples > 0 {
            self.skip_samples -= 1;
            return;
        }
        // Slow exponential decay on FSK frequency envelope bounds so DC drift adapts smoothly
        self.env_max = (self.env_max * 0.9985).max(fm_norm);
        self.env_min = (self.env_min * 0.9985).min(fm_norm);

        let span = self.env_max - self.env_min;
        self.cur_len += 1;

        // Require meaningful FSK frequency deviation (~8 kHz at 250 kS/s => fm_norm span > 0.04 rad/sample)
        if span < 0.045 {
            return;
        }

        let mid = 0.5 * (self.env_max + self.env_min);
        let hyst = 0.14 * span;

        if !self.initialized {
            if fm_norm > mid + hyst {
                self.initialized = true;
                self.active_high = true;
                self.cur_len = 1;
            } else if fm_norm < mid - hyst {
                self.initialized = true;
                self.active_high = false;
                self.cur_len = 1;
            }
            return;
        }

        if self.active_high && fm_norm < mid - hyst {
            // High -> Low transition: end of FSK mark pulse
            self.pending_pulse = self.cur_len;
            self.cur_len = 0;
            self.active_high = false;
        } else if !self.active_high && fm_norm > mid + hyst {
            // Low -> High transition: end of FSK space gap
            if self.pending_pulse > 0 || !self.pulses.is_empty() {
                if self.pulses.len() < MAX_PULSES {
                    self.pulses.push(self.pending_pulse.max(1));
                    self.gaps.push(self.cur_len.max(1));
                }
            }
            self.pending_pulse = 0;
            self.cur_len = 0;
            self.active_high = true;
        }
    }

    fn finalize(&mut self, sample_rate: u32, low_est: f32, high_est: f32) -> Option<PulseData> {
        if self.initialized {
            if self.active_high && self.cur_len > 1 && self.pulses.len() < MAX_PULSES {
                self.pulses.push(self.cur_len);
                self.gaps.push((sample_rate / 40) as i32);
            } else if !self.active_high && self.pending_pulse > 0 && self.pulses.len() < MAX_PULSES {
                self.pulses.push(self.pending_pulse);
                self.gaps.push(self.cur_len.max((sample_rate / 40) as i32));
            }
        }

        if self.pulses.len() < 12 {
            return None;
        }

        let rad_to_hz = (sample_rate as f32) / std::f32::consts::TAU;
        let mut out = PulseData::new(sample_rate, true);
        out.pulse.extend_from_slice(&self.pulses);
        out.gap.extend_from_slice(&self.gaps);
        out.ook_low_est = low_est;
        out.ook_high_est = high_est;
        out.fsk_f1_hz = self.env_max * rad_to_hz;
        out.fsk_f2_hz = self.env_min * rad_to_hz;
        Some(out)
    }
}

/// Real-time OOK + 2-FSK pulse package detector operating on ~250 kS/s complex baseband IQ.
pub struct PulseDetector {
    state: OokState,
    env_lp: f32,
    fm_lp: f32,
    prev_z: Complex32,
    low_est: f32,
    high_est: f32,
    lead_in: u32,
    pulse_len: i32,
    gap_len: i32,
    current_ook: PulseData,
    fsk: FskTracker,
    pub snr_threshold_db: f32,
}

impl Default for PulseDetector {
    fn default() -> Self {
        Self {
            state: OokState::Idle,
            env_lp: 0.0,
            fm_lp: 0.0,
            prev_z: Complex32::new(1.0, 0.0),
            low_est: 0.002,
            high_est: 0.02,
            lead_in: 0,
            pulse_len: 0,
            gap_len: 0,
            current_ook: PulseData::new(250_000, false),
            fsk: FskTracker::default(),
            snr_threshold_db: 9.0,
        }
    }
}

impl PulseDetector {
    pub fn reset(&mut self) {
        self.state = OokState::Idle;
        self.lead_in = 0;
        self.pulse_len = 0;
        self.gap_len = 0;
        self.current_ook.clear(250_000, false);
        self.fsk.reset();
    }

    pub fn process_iq(
        &mut self,
        iq: &[Complex32],
        sample_rate: u32,
        filter: IsmModFilter,
        out_packages: &mut Vec<PulseData>,
    ) {
        let sr = sample_rate.max(50_000);
        let min_pulse_samples = ((sr as f32 * 28e-6).round() as i32).max(3);
        let max_gap_samples = ((sr as f32 * 0.016).round() as i32).max(200); // 16 ms EOP silence
        let max_pulse_samples = ((sr as f32 * 0.120).round() as i32).max(2000); // 120 ms max carrier
        let min_high_amp = 10.0f32.powf(-36.0 / 20.0); // -36 dBFS floor
        let snr_ratio = 10.0f32.powf(self.snr_threshold_db.clamp(5.0, 28.0) / 20.0);

        for &z in iq {
            // Fast magnitude envelope + 1-pole ~60 kHz smoothing filter
            let mag = z.norm();
            self.env_lp += 0.45 * (mag - self.env_lp);
            let am = self.env_lp;

            // Instantaneous FM discriminator (radians/sample in [-pi, pi])
            let prod = z * self.prev_z.conj();
            self.prev_z = z;
            let fm_raw = prod.im.atan2(prod.re);
            self.fm_lp += 0.55 * (fm_raw - self.fm_lp);

            let thresh = (0.5 * (self.low_est + self.high_est.min(1.0))).max(min_high_amp);
            let hyst = 0.125 * thresh;

            match self.state {
                OokState::Idle => {
                    // Track background noise floor slowly
                    self.low_est += (am - self.low_est) * (1.0 / 1024.0);
                    self.low_est = self.low_est.clamp(1e-5, 0.5);
                    self.high_est = (self.low_est * snr_ratio).max(min_high_amp);

                    if self.lead_in < 512 {
                        self.lead_in += 1;
                        continue;
                    }

                    if am > thresh + hyst {
                        self.current_ook.clear(sr, false);
                        self.fsk.reset();
                        self.pulse_len = 1;
                        self.gap_len = 0;
                        self.high_est = self.high_est.max(am);
                        self.fsk.step(self.fm_lp);
                        self.state = OokState::Pulse;
                    }
                }

                OokState::Pulse => {
                    self.pulse_len += 1;
                    if am > self.high_est {
                        self.high_est += 0.25 * (am - self.high_est);
                    } else {
                        self.high_est -= 0.0005 * (self.high_est - am).max(0.0);
                    }
                    self.fsk.step(self.fm_lp);

                    if am < thresh - hyst || self.pulse_len >= max_pulse_samples {
                        if self.pulse_len < min_pulse_samples {
                            if self.current_ook.pulse.is_empty() {
                                self.state = OokState::Idle;
                            } else {
                                self.gap_len = self.pulse_len;
                                self.state = OokState::Gap;
                            }
                        } else {
                            if self.current_ook.pulse.len() < MAX_PULSES {
                                self.current_ook.pulse.push(self.pulse_len);
                            }
                            // Check if this single long carrier burst was actually a 2-FSK frame!
                            if filter != IsmModFilter::OokOnly && self.fsk.pulses.len() >= 12 {
                                if let Some(fsk_pkg) =
                                    self.fsk.finalize(sr, self.low_est, self.high_est)
                                {
                                    out_packages.push(fsk_pkg);
                                }
                            }
                            self.fsk.reset();
                            self.pulse_len = 0;
                            self.gap_len = 1;
                            self.state = OokState::Gap;
                        }
                    }
                }

                OokState::Gap => {
                    self.gap_len += 1;

                    if am > thresh + hyst {
                        if self.current_ook.gap.len() < self.current_ook.pulse.len() {
                            self.current_ook.gap.push(self.gap_len);
                        }
                        if self.current_ook.pulse.len() >= MAX_PULSES {
                            self.emit_ook_if_valid(filter, out_packages);
                            self.state = OokState::Idle;
                        } else {
                            self.pulse_len = 1;
                            self.fsk.reset();
                            self.fsk.step(self.fm_lp);
                            self.state = OokState::Pulse;
                        }
                    } else if self.gap_len >= max_gap_samples {
                        if self.current_ook.gap.len() < self.current_ook.pulse.len() {
                            self.current_ook.gap.push(self.gap_len);
                        }
                        self.emit_ook_if_valid(filter, out_packages);
                        self.state = OokState::Idle;
                    }
                }
            }
        }
    }

    fn emit_ook_if_valid(&mut self, filter: IsmModFilter, out_packages: &mut Vec<PulseData>) {
        if filter != IsmModFilter::FskOnly && self.current_ook.num_pulses() >= 12 {
            let mut pkg = PulseData::new(self.current_ook.sample_rate, false);
            pkg.pulse.extend_from_slice(&self.current_ook.pulse);
            pkg.gap.extend_from_slice(&self.current_ook.gap);
            pkg.ook_low_est = self.low_est;
            pkg.ook_high_est = self.high_est;
            out_packages.push(pkg);
        }
        self.current_ook.pulse.clear();
        self.current_ook.gap.clear();
    }
}

// ---------------------------------------------------------------------------
// Pulse Slicers (1:1 Rust port of `merbanan/rtl_433/src/pulse_slicer.c`)
// ---------------------------------------------------------------------------

pub fn slice_pulses<F>(pulses: &PulseData, params: &SlicerParams, mut on_bitbuffer: F)
where
    F: FnMut(&BitBuffer),
{
    if pulses.is_fsk != params.modulation.is_fsk() {
        return;
    }
    match params.modulation {
        ModulationKind::OokPpm => slice_ppm(pulses, params, &mut on_bitbuffer),
        ModulationKind::OokPwm | ModulationKind::FskPwm => {
            slice_pwm(pulses, params, &mut on_bitbuffer)
        }
        ModulationKind::OokPcm | ModulationKind::FskPcm => {
            slice_pcm(pulses, params, &mut on_bitbuffer)
        }
        ModulationKind::OokManchesterZerobit | ModulationKind::FskManchesterZerobit => {
            slice_manchester_zerobit(pulses, params, &mut on_bitbuffer)
        }
        ModulationKind::OokDmc => slice_dmc(pulses, params, &mut on_bitbuffer),
    }
}

fn slice_ppm<F: FnMut(&BitBuffer)>(pulses: &PulseData, p: &SlicerParams, on_bb: &mut F) {
    let spu = pulses.sample_rate as f32 / 1.0e6;
    let s_short = (p.short_width_us * spu).round() as i32;
    let s_long = (p.long_width_us * spu).round() as i32;
    let s_reset = (p.reset_limit_us * spu).round() as i32;
    let s_gap = (p.gap_limit_us * spu).round() as i32;
    let s_sync = (p.sync_width_us * spu).round() as i32;
    let s_tol = (p.tolerance_us * spu).round() as i32;

    if s_short <= 0 || s_long <= 0 || s_reset <= 0 {
        return;
    }

    let (zero_l, zero_u, one_l, one_u, sync_l, sync_u) = if s_tol > 0 {
        let (sl, su) = if s_sync > 0 {
            (s_sync - s_tol, s_sync + s_tol)
        } else {
            (0, 0)
        };
        (
            s_short - s_tol,
            s_short + s_tol,
            s_long - s_tol,
            s_long + s_tol,
            sl,
            su,
        )
    } else {
        let mid = (s_short + s_long) / 2 + 1;
        let lim = if s_gap > 0 { s_gap } else { s_reset };
        (0, mid, mid - 1, lim, 0, 0)
    };

    let mut bits = BitBuffer::new();
    let n_pulses = pulses.num_pulses();
    for n in 0..n_pulses {
        let g = pulses.gap[n];
        if g > zero_l && g < zero_u {
            bits.add_bit(0);
        } else if g > one_l && g < one_u {
            bits.add_bit(1);
        } else if sync_u > sync_l && g > sync_l && g < sync_u {
            bits.add_sync();
        } else if g < s_reset {
            bits.add_row();
        }

        if (n + 1 == n_pulses || g >= s_reset) && bits.has_data() {
            on_bb(&bits);
            bits.clear();
        }
    }
}

fn slice_pwm<F: FnMut(&BitBuffer)>(pulses: &PulseData, p: &SlicerParams, on_bb: &mut F) {
    let spu = pulses.sample_rate as f32 / 1.0e6;
    let s_short = (p.short_width_us * spu).round() as i32;
    let s_long = (p.long_width_us * spu).round() as i32;
    let s_reset = (p.reset_limit_us * spu).round() as i32;
    let s_gap = (p.gap_limit_us * spu).round() as i32;
    let s_sync = (p.sync_width_us * spu).round() as i32;
    let s_tol = (p.tolerance_us * spu).round() as i32;

    if s_short <= 0 || s_long <= 0 || s_reset <= 0 {
        return;
    }

    let (one_l, one_u, zero_l, zero_u, sync_l, sync_u) = if s_tol > 0 {
        let (sl, su) = if s_sync > 0 {
            (s_sync - s_tol, s_sync + s_tol)
        } else {
            (0, 0)
        };
        (
            s_short - s_tol,
            s_short + s_tol,
            s_long - s_tol,
            s_long + s_tol,
            sl,
            su,
        )
    } else if s_sync <= 0 {
        let mid = (s_short + s_long) / 2 + 1;
        (0, mid, mid - 1, i32::MAX, 0, 0)
    } else if s_sync < s_short {
        let su = (s_sync + s_short) / 2 + 1;
        let ou = (s_short + s_long) / 2 + 1;
        (su - 1, ou, ou - 1, i32::MAX, 0, su)
    } else if s_sync < s_long {
        let ou = (s_short + s_sync) / 2 + 1;
        let su = (s_sync + s_long) / 2 + 1;
        (0, ou, su - 1, i32::MAX, ou - 1, su)
    } else {
        let ou = (s_short + s_long) / 2 + 1;
        let zu = (s_long + s_sync) / 2 + 1;
        (0, ou, ou - 1, zu, zu - 1, i32::MAX)
    };

    let mut bits = BitBuffer::new();
    let n_pulses = pulses.num_pulses();
    for n in 0..n_pulses {
        let w = pulses.pulse[n];
        let g = pulses.gap[n];

        if w > one_l && w < one_u {
            bits.add_bit(1);
        } else if w > zero_l && w < zero_u {
            bits.add_bit(0);
        } else if sync_u > sync_l && w > sync_l && w < sync_u {
            bits.add_sync();
        } else if w <= one_l {
            // Ignore spurious glitch
        } else {
            bits.add_row();
        }

        if (n + 1 == n_pulses || g > s_reset) && bits.has_data() {
            on_bb(&bits);
            bits.clear();
        } else if s_gap > 0 && g > s_gap && bits.has_data() {
            bits.add_row();
        }
    }
}

fn slice_pcm<F: FnMut(&BitBuffer)>(pulses: &PulseData, p: &SlicerParams, on_bb: &mut F) {
    let spu = pulses.sample_rate as f32 / 1.0e6;
    let s_short = (p.short_width_us * spu).round() as i32;
    let s_long = (p.long_width_us * spu).round() as i32;
    let s_reset = (p.reset_limit_us * spu).round() as i32;
    let s_gap = (p.gap_limit_us * spu).round() as i32;
    let mut s_tol = (p.tolerance_us * spu).round() as i32;

    if s_short <= 0 || s_long <= 0 || s_reset <= 0 {
        return;
    }
    if s_tol <= 0 {
        s_tol = (s_long / 4).max(1);
    }

    let mut f_short = 1.0f32 / (p.short_width_us * spu);
    let mut f_long = 1.0f32 / (p.long_width_us * spu);
    let gap_limit = if s_gap > 0 { s_gap } else { s_reset };
    let max_zeros = (gap_limit / s_long).max(1);
    let n_pulses = pulses.num_pulses();

    // NRZ preamble clock refinement (essential for FSK sensors like WH24/WH65, Bresser-5in1, Renault TPMS)
    if (p.short_width_us - p.long_width_us).abs() < 0.5 {
        let mut nrz_width = 0i32;
        let mut nrz_count = 0i32;
        for n in 0..n_pulses {
            let pw = pulses.pulse[n];
            let gw = pulses.gap[n];
            if (pw - s_short).abs() <= s_tol {
                nrz_width += pw;
                nrz_count += 1;
            } else if (pw - 2 * s_short).abs() <= s_tol {
                nrz_width += pw;
                nrz_count += 2;
            }
            if (gw - s_long).abs() <= s_tol {
                nrz_width += gw;
                nrz_count += 1;
            } else if (gw - 2 * s_long).abs() <= s_tol {
                nrz_width += gw;
                nrz_count += 2;
            }
        }
        if nrz_count > 20 && nrz_width > 0 {
            let refined = (nrz_count as f32) / (nrz_width as f32);
            f_short = refined;
            f_long = refined;
        }
    }

    let is_rz = (s_short - s_long).abs() > 1;
    let mut bits = BitBuffer::new();

    for n in 0..n_pulses {
        let pw = pulses.pulse[n];
        let gw = pulses.gap[n];
        let highs = ((pw as f32) * f_short + 0.5).floor() as i32;
        let mut lows = (((gw + s_short - s_long) as f32) * f_long + 0.5).floor() as i32;

        for _ in 0..highs.clamp(0, 256) {
            bits.add_bit(1);
        }
        lows = lows.clamp(0, max_zeros.min(256));
        for _ in 0..lows {
            bits.add_bit(0);
        }

        if is_rz && (pw - s_short).abs() > s_tol {
            bits.clear();
        } else if gw > gap_limit && gw <= s_reset {
            bits.add_row();
        }

        if (n + 1 == n_pulses || gw > s_reset) && bits.has_data() {
            on_bb(&bits);
            bits.clear();
        }
    }
}

fn slice_manchester_zerobit<F: FnMut(&BitBuffer)>(
    pulses: &PulseData,
    p: &SlicerParams,
    on_bb: &mut F,
) {
    let spu = pulses.sample_rate as f32 / 1.0e6;
    let s_short = (p.short_width_us * spu).round() as i32;
    let s_reset = (p.reset_limit_us * spu).round() as i32;
    let s_tol = (p.tolerance_us * spu).round() as i32;

    if s_short <= 0 || s_reset <= 0 {
        return;
    }

    let thresh_15 = (s_short * 3) / 2;
    let mut time_since_last = 0i32;
    let mut bits = BitBuffer::new();
    bits.add_bit(0);

    let n_pulses = pulses.num_pulses();
    for n in 0..n_pulses {
        let pw = pulses.pulse[n];
        let gw = pulses.gap[n];

        if s_tol > 0
            && (pw < s_short - s_tol
                || pw > s_short * 2 + s_tol
                || gw < s_short - s_tol
                || gw > s_short * 2 + s_tol)
        {
            if pw > thresh_15 && pw <= s_short * 2 + s_tol {
                bits.add_bit(1);
            }
            bits.add_row();
            bits.add_bit(0);
            time_since_last = 0;
        } else if pw + time_since_last > thresh_15 {
            bits.add_bit(1);
            time_since_last = 0;
        } else {
            time_since_last += pw;
        }

        if (n + 1 == n_pulses || gw > s_reset) && bits.has_data() {
            on_bb(&bits);
            bits.clear();
            bits.add_bit(0);
            time_since_last = 0;
        } else if gw + time_since_last > thresh_15 {
            bits.add_bit(0);
            time_since_last = 0;
        } else {
            time_since_last += gw;
        }
    }
}

fn slice_dmc<F: FnMut(&BitBuffer)>(pulses: &PulseData, p: &SlicerParams, on_bb: &mut F) {
    let spu = pulses.sample_rate as f32 / 1.0e6;
    let s_short = (p.short_width_us * spu).round() as i32;
    let s_long = (p.long_width_us * spu).round() as i32;
    let s_reset = (p.reset_limit_us * spu).round() as i32;
    let s_tol = if p.tolerance_us > 0.0 {
        (p.tolerance_us * spu).round() as i32
    } else {
        (s_short / 3).max(1)
    };

    if s_short <= 0 || s_long <= 0 || s_reset <= 0 {
        return;
    }

    let n_syms = pulses.num_pulses() * 2;
    let get_sym = |idx: usize| -> i32 {
        if idx.is_multiple_of(2) {
            pulses.pulse[idx / 2]
        } else {
            pulses.gap[idx / 2]
        }
    };

    let mut bits = BitBuffer::new();
    let mut n = 0usize;
    while n < n_syms {
        let sym = get_sym(n);
        if (sym - s_short).abs() <= s_tol {
            bits.add_bit(1);
            let next_sym = if n + 1 < n_syms {
                n += 1;
                get_sym(n)
            } else {
                0
            };
            if (next_sym - s_short).abs() > s_tol {
                if next_sym >= s_reset - s_tol && bits.has_data() {
                    on_bb(&bits);
                    bits.clear();
                } else {
                    bits.add_row();
                }
            }
        } else if (sym - s_long).abs() <= s_tol {
            bits.add_bit(0);
        } else if sym >= s_reset - s_tol && bits.has_data() {
            on_bb(&bits);
            bits.clear();
        } else {
            bits.add_row();
        }
        n += 1;
    }
    if bits.has_data() {
        on_bb(&bits);
    }
}
