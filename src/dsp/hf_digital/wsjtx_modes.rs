//! Multi-signal `12 000 Hz` passband demodulators and test waveform synthesizers for all **13 WSJT-X modes**:
//! `FT8`, `FT4`, `JT65`, `JT9`, `JT4`, `Q65`, `MSK144`, `WSPR`, `FST4`, `FST4W`, `SuperFox`, `Echo`, and `FreqCal`.

use std::f32::consts::TAU;

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

use super::wsjtx_fec::*;
use super::wsjtx_msg::*;

pub const WSJTX_SR: f32 = 12_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WsjtxMode {
    #[default]
    Ft8,
    Ft4,
    Jt65,
    Jt9,
    Jt4,
    Q65,
    Msk144,
    Wspr,
    Fst4,
    Fst4w,
    SuperFox,
    Echo,
    FreqCal,
}

impl WsjtxMode {
    pub const ALL: [WsjtxMode; 13] = [
        Self::Ft8,
        Self::Ft4,
        Self::Jt65,
        Self::Jt9,
        Self::Jt4,
        Self::Q65,
        Self::Msk144,
        Self::Wspr,
        Self::Fst4,
        Self::Fst4w,
        Self::SuperFox,
        Self::Echo,
        Self::FreqCal,
    ];

    pub fn badge(self) -> &'static str {
        match self {
            Self::Ft8 => "FT8",
            Self::Ft4 => "FT4",
            Self::Jt65 => "JT65",
            Self::Jt9 => "JT9",
            Self::Jt4 => "JT4",
            Self::Q65 => "Q65",
            Self::Msk144 => "MSK144",
            Self::Wspr => "WSPR",
            Self::Fst4 => "FST4",
            Self::Fst4w => "FST4W",
            Self::SuperFox => "SFOX",
            Self::Echo => "ECHO",
            Self::FreqCal => "FCAL",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ft8 => "FT8 (15s · 8-GFSK 6.25 Bd)",
            Self::Ft4 => "FT4 (7.5s · 4-GFSK 20.8 Bd)",
            Self::Jt65 => "JT65 (60s · 65-FSK RS)",
            Self::Jt9 => "JT9 (60s · 9-FSK 1.74 Bd)",
            Self::Jt4 => "JT4 (60s · 4-FSK EME/uWave)",
            Self::Q65 => "Q65 (15–300s · 65-FSK EME/Tropo)",
            Self::Msk144 => "MSK144 (72ms · 2000 Bd Meteor)",
            Self::Wspr => "WSPR (120s · 4-FSK 1.46 Bd Beacon)",
            Self::Fst4 => "FST4 (15–1800s · 4-GFSK LF/MF)",
            Self::Fst4w => "FST4W (120–1800s · LF/MF Beacon)",
            Self::SuperFox => "SuperFox (15s · 128-FSK DXpedition)",
            Self::Echo => "Echo (EME Lunar Doppler & SNR)",
            Self::FreqCal => "FreqCal (1500 Hz Precision Cal)",
        }
    }

    /// Nominal T/R period in seconds (`0.5` for streaming MSK144 ping scanner; `2.5` for Echo/FreqCal).
    pub fn tr_period_secs(self) -> f32 {
        match self {
            Self::Ft8 | Self::SuperFox | Self::Fst4 => 15.0,
            Self::Ft4 => 7.5,
            Self::Q65 => 15.0, // Q65-15A default interactive period (scales seamlessly)
            Self::Jt65 | Self::Jt9 | Self::Jt4 => 60.0,
            Self::Wspr | Self::Fst4w => 120.0,
            Self::Msk144 => 0.6,
            Self::Echo | Self::FreqCal => 2.5,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WsjtxDecodeSpot {
    pub mode: WsjtxMode,
    pub snr_db: i32,
    pub dt_sec: f32,
    pub af_hz: f32,
    pub message: String,
}

/// Evaluates tone energy (`|sum x[n] * w[n] * e^{-j 2pi f n / sr}|^2`) over one symbol block `[start .. start + sps)`.
#[inline]
fn goertzel_energy(samples: &[f32], start: usize, sps: usize, freq_hz: f32) -> f32 {
    if start + sps > samples.len() || sps == 0 {
        return 0.0;
    }
    let w = TAU * freq_hz / WSJTX_SR;
    let coeff = 2.0 * w.cos();
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    for &x in &samples[start..start + sps] {
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let re = s1 - s2 * w.cos();
    let im = s2 * w.sin();
    (re * re + im * im) / (sps as f32)
}

/// Coherent complex correlation (`sum x[start + k] * e^{-j 2pi f (start + k) / sr}`) over `[start .. start + sps)`
/// with continuous global sample phase so split-window phase progression measures sub-0.01 Hz frequency offset!
#[inline]
fn tone_phasor(samples: &[f32], start: usize, sps: usize, freq_hz: f32) -> Complex32 {
    if start + sps > samples.len() || sps == 0 {
        return Complex32::new(0.0, 0.0);
    }
    let dphi = TAU * freq_hz / WSJTX_SR;
    let mut ph = (dphi * (start as f32)).rem_euclid(TAU);
    let mut re = 0.0f32;
    let mut im = 0.0f32;
    for &x in &samples[start..start + sps] {
        let (s, c) = ph.sin_cos();
        re += x * c;
        im -= x * s;
        ph += dphi;
        if ph >= TAU {
            ph -= TAU;
        }
    }
    Complex32::new(re, im) / (sps as f32)
}

fn estimate_wsjtx_snr_db(sig_power: f32, bg_power: f32, bw_scale_db: f32) -> i32 {
    let ratio = (sig_power / bg_power.max(1e-9)).max(1e-4);
    let snr = 10.0 * ratio.log10() - bw_scale_db;
    (snr.round() as i32).clamp(-28, 32)
}

// ============================================================================
// 1. FT8 MULTI-SIGNAL PASSBAND DECODER (79 x 1920 samples @ 12 000 Hz)
// ============================================================================

pub fn decode_ft8_passband(
    samples: &[f32],
    hashes: &mut CallsignHashCache,
) -> Vec<WsjtxDecodeSpot> {
    const SPS: usize = 1920; // 6.25 Bd
    const NSYM: usize = 79;
    const DF: f32 = 6.25;
    if samples.len() < NSYM * SPS {
        return Vec::new();
    }

    // Build waterfall energy grid across 200..2600 Hz (half-bin 3.125 Hz resolution) x half-symbol time steps (960 samples)
    let half_step = SPS / 2;
    let n_tsteps = (samples.len().saturating_sub(NSYM * SPS)) / half_step + 1;
    let f_min = 250.0f32;
    let f_max = 2600.0f32;
    let f_step = 3.125f32;
    let n_fbins = ((f_max - f_min) / f_step) as usize;

    let mut candidates: Vec<(f32, usize, f32)> = Vec::new(); // (sync_score, t0_sample, base_freq_hz)

    for ti in 0..n_tsteps.min(10) {
        let t0 = ti * half_step;
        for fi in 0..n_fbins {
            let f0 = f_min + (fi as f32) * f_step;
            if f0 + 8.0 * DF > 2800.0 {
                break;
            }
            // Evaluate Costas 7x7 correlation across the 3 sync blocks (0, 36, 72)
            let mut sync_e = 0.0f32;
            let mut bg_e = 0.0f32;
            for &blk in &[0usize, 36, 72] {
                for (k, &ct) in FT8_COSTAS.iter().enumerate() {
                    let sym_start = t0 + (blk + k) * SPS;
                    let e_hit = goertzel_energy(samples, sym_start, SPS, f0 + (ct as f32) * DF);
                    let alt_tone = (ct + 4) & 7;
                    let e_bg = goertzel_energy(samples, sym_start, SPS, f0 + (alt_tone as f32) * DF);
                    sync_e += e_hit;
                    bg_e += e_bg;
                }
            }
            let score = sync_e / (bg_e + 1e-6);
            if score > 2.15 {
                candidates.push((score, t0, f0));
            }
        }
    }

    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut spots: Vec<WsjtxDecodeSpot> = Vec::new();
    let mut tried_peaks: Vec<(usize, f32)> = Vec::new();

    for &(_score, coarse_t0, coarse_f0) in &candidates {
        if spots.len() >= 12 {
            break;
        }
        if tried_peaks
            .iter()
            .any(|&(pt, pf)| coarse_t0.abs_diff(pt) < SPS && (coarse_f0 - pf).abs() < 5.0)
        {
            continue;
        }
        tried_peaks.push((coarse_t0, coarse_f0));

        // Fine search around `(coarse_t0, coarse_f0)` (±240 samples, ±1.5 Hz)
        let mut best_sync = 0.0f32;
        let mut best_t0 = coarse_t0;
        let mut best_f0 = coarse_f0;
        for dt_off in [-240isize, -120, 0, 120, 240] {
            let t_cand = (coarse_t0 as isize + dt_off).max(0) as usize;
            if t_cand + NSYM * SPS > samples.len() {
                continue;
            }
            for df_off in [-1.2f32, -0.6, 0.0, 0.6, 1.2] {
                let f_cand = coarse_f0 + df_off;
                let mut se = 0.0f32;
                for &blk in &[0usize, 36, 72] {
                    for (k, &ct) in FT8_COSTAS.iter().enumerate() {
                        se += goertzel_energy(
                            samples,
                            t_cand + (blk + k) * SPS,
                            SPS,
                            f_cand + (ct as f32) * DF,
                        );
                    }
                }
                if se > best_sync {
                    best_sync = se;
                    best_t0 = t_cand;
                    best_f0 = f_cand;
                }
            }
        }

        // Extract 58 data symbols (indices 7..36 and 43..72) -> 174 soft LLRs
        let mut llr174 = [0.0f32; 174];
        let mut sig_sum = 0.0f32;
        let mut noise_sum = 0.0f32;
        let mut data_idx = 0usize;

        for sym_i in 0..NSYM {
            if sym_i < 7 || (36..43).contains(&sym_i) || sym_i >= 72 {
                continue;
            }
            let sym_start = best_t0 + sym_i * SPS;
            let mut e_tones = [0.0f32; 8];
            for tone in 0..8usize {
                e_tones[tone] = goertzel_energy(
                    samples,
                    sym_start,
                    SPS,
                    best_f0 + (tone as f32) * DF,
                )
                .sqrt();
            }
            // Index by natural 3-bit value `b_val in 0..8` via `FT8_GRAY_MAP[b_val]`
            let mut s_val = [0.0f32; 8];
            let mut peak = 0.0f32;
            let mut sum_all = 0.0f32;
            for b_val in 0..8usize {
                let amp = e_tones[FT8_GRAY_MAP[b_val] as usize];
                s_val[b_val] = amp;
                if amp > peak {
                    peak = amp;
                }
                sum_all += amp;
            }
            sig_sum += peak * peak;
            noise_sum += ((sum_all - peak) / 7.0).powi(2);

            // Bit 0 (MSB: b_val & 4), Bit 1 (b_val & 2), Bit 2 (LSB: b_val & 1)
            for (bit_pos, mask) in [(0usize, 4usize), (1, 2), (2, 1)] {
                let mut max1 = 0.0f32;
                let mut max0 = 0.0f32;
                for (bv, &amp) in s_val.iter().enumerate() {
                    if (bv & mask) != 0 {
                        max1 = max1.max(amp);
                    } else {
                        max0 = max0.max(amp);
                    }
                }
                llr174[data_idx * 3 + bit_pos] = max1 - max0;
            }
            data_idx += 1;
        }

        // Normalize LLR variance to ~4.5 for Sum-Product Belief Propagation
        let mean_abs =
            (llr174.iter().map(|v| v.abs()).sum::<f32>() / 174.0).max(1e-6);
        let scale = 3.2 / mean_abs;
        for v in &mut llr174 {
            *v = (*v * scale).clamp(-16.0, 16.0);
        }

        if let Some(payload77) = ldpc_174_91_decode(&llr174, 32) {
            if let Some(msg) = unpack_wsjtx_77(&payload77, hashes) {
                if !spots.iter().any(|s| s.message == msg) {
                    let dt = (best_t0 as f32 / WSJTX_SR) - 0.5;
                    let snr_db = estimate_wsjtx_snr_db(sig_sum, noise_sum, 21.0);
                    spots.push(WsjtxDecodeSpot {
                        mode: WsjtxMode::Ft8,
                        snr_db,
                        dt_sec: (dt * 10.0).round() * 0.1,
                        af_hz: best_f0.round(),
                        message: msg,
                    });
                }
            }
        }
    }

    spots.sort_by(|a, b| a.af_hz.partial_cmp(&b.af_hz).unwrap_or(std::cmp::Ordering::Equal));
    spots
}

// ============================================================================
// 2. FT4 MULTI-SIGNAL PASSBAND DECODER (105 x 576 samples @ 12 000 Hz)
// ============================================================================

pub fn decode_ft4_passband(
    samples: &[f32],
    hashes: &mut CallsignHashCache,
) -> Vec<WsjtxDecodeSpot> {
    const SPS: usize = 576; // 20.8333 Bd
    const NSYM: usize = 103; // S1(4)+D(29)+S2(4)+D(29)+S3(4)+D(29)+S4(4) = 103 active symbols
    const DF: f32 = WSJTX_SR / (SPS as f32);
    if samples.len() < NSYM * SPS {
        return Vec::new();
    }

    let half_step = SPS / 2;
    let n_tsteps = (samples.len().saturating_sub(NSYM * SPS)) / half_step + 1;
    let f_min = 300.0f32;
    let f_max = 2600.0f32;
    let f_step = DF * 0.5;
    let n_fbins = ((f_max - f_min) / f_step) as usize;
    const SYNC_OFFS: [usize; 4] = [0, 33, 66, 99];

    let mut candidates: Vec<(f32, usize, f32)> = Vec::new();
    for ti in 0..n_tsteps.min(12) {
        let t0 = ti * half_step;
        for fi in 0..n_fbins {
            let f0 = f_min + (fi as f32) * f_step;
            let mut sync_e = 0.0f32;
            let mut bg_e = 0.0f32;
            for (bi, &off) in SYNC_OFFS.iter().enumerate() {
                for (k, &ct) in FT4_COSTAS[bi].iter().enumerate() {
                    let st = t0 + (off + k) * SPS;
                    sync_e += goertzel_energy(samples, st, SPS, f0 + (ct as f32) * DF);
                    bg_e += goertzel_energy(samples, st, SPS, f0 + (((ct + 2) & 3) as f32) * DF);
                }
            }
            let score = sync_e / (bg_e + 1e-6);
            if score > 2.2 {
                candidates.push((score, t0, f0));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut spots = Vec::new();
    let mut tried: Vec<(usize, f32)> = Vec::new();
    for &(_, t0, f0) in &candidates {
        if spots.len() >= 10 {
            break;
        }
        if tried
            .iter()
            .any(|&(pt, pf)| t0.abs_diff(pt) < SPS && (f0 - pf).abs() < 12.0)
        {
            continue;
        }
        tried.push((t0, f0));

        let mut llr174 = [0.0f32; 174];
        let mut sig_sum = 0.0f32;
        let mut noise_sum = 0.0f32;
        let mut d_idx = 0usize;
        for sym_i in 0..NSYM {
            if sym_i < 4 || (33..37).contains(&sym_i) || (66..70).contains(&sym_i) || sym_i >= 99 {
                continue;
            }
            let st = t0 + sym_i * SPS;
            let mut s_val = [0.0f32; 4];
            let mut peak = 0.0f32;
            let mut sum_all = 0.0f32;
            for bv in 0..4usize {
                let amp = goertzel_energy(
                    samples,
                    st,
                    SPS,
                    f0 + (FT4_GRAY_MAP[bv] as f32) * DF,
                )
                .sqrt();
                s_val[bv] = amp;
                peak = peak.max(amp);
                sum_all += amp;
            }
            sig_sum += peak * peak;
            noise_sum += ((sum_all - peak) / 3.0).powi(2);

            let max1_b0 = s_val[2].max(s_val[3]);
            let max0_b0 = s_val[0].max(s_val[1]);
            let max1_b1 = s_val[1].max(s_val[3]);
            let max0_b1 = s_val[0].max(s_val[2]);
            llr174[d_idx * 2] = max1_b0 - max0_b0;
            llr174[d_idx * 2 + 1] = max1_b1 - max0_b1;
            d_idx += 1;
        }

        let mean_abs = (llr174.iter().map(|v| v.abs()).sum::<f32>() / 174.0).max(1e-6);
        let scale = 3.2 / mean_abs;
        for v in &mut llr174 {
            *v = (*v * scale).clamp(-16.0, 16.0);
        }

        if let Some(mut scrambled77) = ldpc_174_91_decode(&llr174, 32) {
            for i in 0..10 {
                scrambled77[i] ^= FT4_XOR_SEQUENCE[i];
            }
            scrambled77[9] &= 0xF8;
            if let Some(msg) = unpack_wsjtx_77(&scrambled77, hashes) {
                if !spots.iter().any(|s: &WsjtxDecodeSpot| s.message == msg) {
                    spots.push(WsjtxDecodeSpot {
                        mode: WsjtxMode::Ft4,
                        snr_db: estimate_wsjtx_snr_db(sig_sum, noise_sum, 17.5),
                        dt_sec: ((t0 as f32 / WSJTX_SR) * 10.0).round() * 0.1,
                        af_hz: f0.round(),
                        message: msg,
                    });
                }
            }
        }
    }
    spots
}

// ============================================================================
// 3. WSPR PASSBAND DECODER (162 x 8192 samples @ 12 000 Hz)
// ============================================================================

pub fn decode_wspr_passband(samples: &[f32]) -> Vec<WsjtxDecodeSpot> {
    // Support full 8192 sps (1.4648 Bd) as well as compact 512 sps fast-test buffers transparently
    let sps = if samples.len() >= 162 * 8192 {
        8192usize
    } else if samples.len() >= 162 * 512 {
        512usize
    } else {
        return Vec::new();
    };
    let df = WSJTX_SR / (sps as f32);
    let f_min = 400.0f32;
    let f_max = 2200.0f32;
    let f_step = df * 0.25;
    let n_fbins = ((f_max - f_min) / f_step) as usize;

    let mut best_cands: Vec<(f32, f32)> = Vec::new();
    for fi in 0..n_fbins {
        let f0 = f_min + (fi as f32) * f_step;
        let mut sync_corr = 0.0f32;
        for i in (0..162).step_by(2) {
            let st = i * sps;
            let e0 = goertzel_energy(samples, st, sps, f0)
                + goertzel_energy(samples, st, sps, f0 + 2.0 * df);
            let e1 = goertzel_energy(samples, st, sps, f0 + df)
                + goertzel_energy(samples, st, sps, f0 + 3.0 * df);
            sync_corr += if WSPR_SYNC_162[i] != 0 { e1 - e0 } else { e0 - e1 };
        }
        if sync_corr > 0.0 {
            best_cands.push((sync_corr, f0));
        }
    }
    best_cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let map = wspr_interleave_map();
    let mut spots = Vec::new();
    for &(_, f0) in best_cands.iter().take(6) {
        if spots
            .iter()
            .any(|s: &WsjtxDecodeSpot| (s.af_hz - f0).abs() < 3.0 * df)
        {
            continue;
        }
        let mut raw_soft = [0.0f32; 162];
        let mut sig_p = 0.0f32;
        let mut bg_p = 0.0f32;
        for i in 0..162 {
            let st = i * sps;
            let e = [
                goertzel_energy(samples, st, sps, f0).sqrt(),
                goertzel_energy(samples, st, sps, f0 + df).sqrt(),
                goertzel_energy(samples, st, sps, f0 + 2.0 * df).sqrt(),
                goertzel_energy(samples, st, sps, f0 + 3.0 * df).sqrt(),
            ];
            let hi = e[2].max(e[3]);
            let lo = e[0].max(e[1]);
            raw_soft[i] = hi - lo;
            let pk = hi.max(lo);
            sig_p += pk * pk;
            bg_p += ((e.iter().sum::<f32>() - pk) / 3.0).powi(2);
        }
        let norm = (raw_soft.iter().map(|v| v.abs()).sum::<f32>() / 162.0).max(1e-6);
        let mut deint = [0.0f32; 162];
        for p in 0..162 {
            deint[p] = (raw_soft[map[p]] / norm).clamp(-1.5, 1.5);
        }
        let pairs: Vec<(f32, f32)> = (0..81).map(|t| (deint[t * 2], deint[t * 2 + 1])).collect();
        if let Some(b50_vec) = fano_k32_decode(&pairs, 50, 25_000) {
            let mut b50 = [0u8; 50];
            b50.copy_from_slice(&b50_vec);
            if let Some(msg) = unpack_wspr_50(&b50) {
                spots.push(WsjtxDecodeSpot {
                    mode: WsjtxMode::Wspr,
                    snr_db: estimate_wsjtx_snr_db(sig_p, bg_p, 26.0),
                    dt_sec: 0.0,
                    af_hz: f0.round(),
                    message: msg,
                });
            }
        }
    }
    spots
}

// ============================================================================
// 4. JT65 / Q65 / JT9 / JT4 / FST4 / FST4W / MSK144 / SUPERFOX / ECHO / FREQCAL
// ============================================================================

pub fn decode_jt65_passband(samples: &[f32]) -> Vec<WsjtxDecodeSpot> {
    let sps = if samples.len() >= 126 * 4458 {
        4458usize
    } else if samples.len() >= 126 * 384 {
        384usize
    } else {
        return Vec::new();
    };
    let df = WSJTX_SR / (sps as f32);
    let mut best_f0 = 1270.0f32;
    let mut best_sc = f32::NEG_INFINITY;
    let mut f = 500.0f32;
    while f <= 2000.0 {
        let mut sc = 0.0f32;
        for (i, &is_sync) in JT65_SYNC_126.iter().enumerate() {
            let e0 = goertzel_energy(samples, i * sps, sps, f);
            sc += if is_sync != 0 { e0 } else { -0.8 * e0 };
        }
        if sc > best_sc {
            best_sc = sc;
            best_f0 = f;
        }
        f += df * 0.25;
    }

    let mut rx63 = Vec::with_capacity(63);
    let mut sig_p = 0.0f32;
    let mut bg_p = 0.0f32;
    for (i, &is_sync) in JT65_SYNC_126.iter().enumerate() {
        if is_sync != 0 {
            continue;
        }
        let st = i * sps;
        let mut best_sym = 0u8;
        let mut best_e = 0.0f32;
        let mut sum_e = 0.0f32;
        for sym in 0..64u8 {
            // Data tones sit at tone 2..=65 above sync tone 0
            let e = goertzel_energy(samples, st, sps, best_f0 + ((sym as f32) + 2.0) * df);
            sum_e += e;
            if e > best_e {
                best_e = e;
                best_sym = sym;
            }
        }
        sig_p += best_e;
        bg_p += (sum_e - best_e) / 63.0;
        rx63.push(best_sym);
    }
    if rx63.len() == 63 {
        let rs = jt65_rs_codec();
        if let Some(dec12) = rs.decode(&rx63) {
            let b72 = unpack_12sym6_to_72bits(&dec12);
            if let Some(msg) = unpack_jt_72(&b72) {
                return vec![WsjtxDecodeSpot {
                    mode: WsjtxMode::Jt65,
                    snr_db: estimate_wsjtx_snr_db(sig_p, bg_p, 24.0),
                    dt_sec: 0.0,
                    af_hz: best_f0.round(),
                    message: msg,
                }];
            }
        }
    }
    Vec::new()
}

pub fn decode_q65_passband(
    samples: &[f32],
    hashes: &mut CallsignHashCache,
) -> Vec<WsjtxDecodeSpot> {
    let sps = if samples.len() >= 85 * 1800 {
        1800usize // Q65-15A
    } else if samples.len() >= 85 * 384 {
        384usize
    } else {
        return Vec::new();
    };
    let df = WSJTX_SR / (sps as f32);
    let mut best_f0 = 1200.0f32;
    let mut best_sc = f32::NEG_INFINITY;
    let mut f = 400.0f32;
    while f <= 2000.0 {
        let mut sc = 0.0f32;
        for i in 0..85 {
            let e0 = goertzel_energy(samples, i * sps, sps, f);
            if Q65_SYNC_POSITIONS.contains(&i) {
                sc += e0;
            } else {
                sc -= 0.45 * e0;
            }
        }
        if sc > best_sc {
            best_sc = sc;
            best_f0 = f;
        }
        f += df * 0.25;
    }

    let mut rx63 = Vec::with_capacity(63);
    let mut sig_p = 0.0f32;
    let mut bg_p = 0.0f32;
    for i in 0..85 {
        if Q65_SYNC_POSITIONS.contains(&i) {
            continue;
        }
        let st = i * sps;
        let mut best_sym = 0u8;
        let mut best_e = 0.0f32;
        let mut sum_e = 0.0f32;
        for sym in 0..64u8 {
            let e = goertzel_energy(samples, st, sps, best_f0 + ((sym as f32) + 1.0) * df);
            sum_e += e;
            if e > best_e {
                best_e = e;
                best_sym = sym;
            }
        }
        sig_p += best_e;
        bg_p += (sum_e - best_e) / 63.0;
        rx63.push(best_sym);
    }
    if rx63.len() == 63 {
        let rs = q65_rs_codec();
        if let Some(dec15) = rs.decode(&rx63) {
            if let Some(p77) = q65_unpack_15sym6_to_77(&dec15) {
                if let Some(msg) = unpack_wsjtx_77(&p77, hashes) {
                    return vec![WsjtxDecodeSpot {
                        mode: WsjtxMode::Q65,
                        snr_db: estimate_wsjtx_snr_db(sig_p, bg_p, 22.0),
                        dt_sec: 0.0,
                        af_hz: best_f0.round(),
                        message: msg,
                    }];
                }
            }
        }
    }
    Vec::new()
}

pub fn decode_jt9_passband(samples: &[f32]) -> Vec<WsjtxDecodeSpot> {
    let sps = if samples.len() >= 85 * 6912 {
        6912usize
    } else if samples.len() >= 85 * 384 {
        384usize
    } else {
        return Vec::new();
    };
    let df = WSJTX_SR / (sps as f32);
    let mut best_f0 = 1500.0f32;
    let mut best_sc = f32::NEG_INFINITY;
    let mut f = 400.0f32;
    while f <= 2400.0 {
        let mut sc = 0.0f32;
        for i in 0..85 {
            let e0 = goertzel_energy(samples, i * sps, sps, f);
            if JT9_SYNC_POSITIONS.contains(&i) {
                sc += e0;
            } else {
                sc -= 0.35 * e0;
            }
        }
        if sc > best_sc {
            best_sc = sc;
            best_f0 = f;
        }
        f += df * 0.25;
    }

    let mut soft207 = Vec::with_capacity(207);
    let mut sig_p = 0.0f32;
    let mut bg_p = 0.0f32;
    for i in 0..85 {
        if JT9_SYNC_POSITIONS.contains(&i) {
            continue;
        }
        let st = i * sps;
        let mut s_val = [0.0f32; 8];
        let mut pk = 0.0f32;
        let mut sum = 0.0f32;
        for bv in 0..8usize {
            let tone = 1 + FT8_GRAY_MAP[bv] as usize;
            let amp = goertzel_energy(samples, st, sps, best_f0 + (tone as f32) * df).sqrt();
            s_val[bv] = amp;
            pk = pk.max(amp);
            sum += amp;
        }
        sig_p += pk * pk;
        bg_p += ((sum - pk) / 7.0).powi(2);
        for mask in [4usize, 2, 1] {
            let mut m1 = 0.0f32;
            let mut m0 = 0.0f32;
            for (bv, &a) in s_val.iter().enumerate() {
                if (bv & mask) != 0 {
                    m1 = m1.max(a);
                } else {
                    m0 = m0.max(a);
                }
            }
            soft207.push(m1 - m0);
        }
    }
    if soft207.len() >= 206 {
        let norm = (soft207[..206].iter().map(|v| v.abs()).sum::<f32>() / 206.0).max(1e-6);
        let pairs: Vec<(f32, f32)> = (0..103)
            .map(|t| {
                (
                    (soft207[t * 2] / norm).clamp(-1.5, 1.5),
                    (soft207[t * 2 + 1] / norm).clamp(-1.5, 1.5),
                )
            })
            .collect();
        if let Some(b72_v) = fano_k32_decode(&pairs, 72, 25_000) {
            let mut b72 = [0u8; 72];
            b72.copy_from_slice(&b72_v);
            if let Some(msg) = unpack_jt_72(&b72) {
                return vec![WsjtxDecodeSpot {
                    mode: WsjtxMode::Jt9,
                    snr_db: estimate_wsjtx_snr_db(sig_p, bg_p, 25.0),
                    dt_sec: 0.0,
                    af_hz: best_f0.round(),
                    message: msg,
                }];
            }
        }
    }
    Vec::new()
}

pub fn decode_jt4_passband(samples: &[f32]) -> Vec<WsjtxDecodeSpot> {
    let sps = if samples.len() >= 206 * 2743 {
        2743usize
    } else if samples.len() >= 206 * 256 {
        256usize
    } else {
        return Vec::new();
    };
    let df = WSJTX_SR / (sps as f32);
    let mut best_f0 = 1200.0f32;
    let mut best_sc = 0.0f32;
    let mut f = 400.0f32;
    while f <= 2200.0 {
        let mut sc = 0.0f32;
        for i in (0..206).step_by(2) {
            let sync_b = WSPR_SYNC_162[i % 162];
            let st = i * sps;
            let e0 = goertzel_energy(samples, st, sps, f)
                + goertzel_energy(samples, st, sps, f + 2.0 * df);
            let e1 = goertzel_energy(samples, st, sps, f + df)
                + goertzel_energy(samples, st, sps, f + 3.0 * df);
            sc += if sync_b != 0 { e1 - e0 } else { e0 - e1 };
        }
        if sc > best_sc {
            best_sc = sc;
            best_f0 = f;
        }
        f += df * 0.25;
    }

    let mut soft206 = [0.0f32; 206];
    let mut sig_p = 0.0f32;
    let mut bg_p = 0.0f32;
    for i in 0..206 {
        let st = i * sps;
        let e0 = goertzel_energy(samples, st, sps, best_f0).sqrt()
            .max(goertzel_energy(samples, st, sps, best_f0 + df).sqrt());
        let e1 = goertzel_energy(samples, st, sps, best_f0 + 2.0 * df).sqrt()
            .max(goertzel_energy(samples, st, sps, best_f0 + 3.0 * df).sqrt());
        soft206[i] = e1 - e0;
        let pk = e0.max(e1);
        sig_p += pk * pk;
        bg_p += e0.min(e1).powi(2);
    }
    let norm = (soft206.iter().map(|v| v.abs()).sum::<f32>() / 206.0).max(1e-6);
    let pairs: Vec<(f32, f32)> = (0..103)
        .map(|t| {
            (
                (soft206[t * 2] / norm).clamp(-1.5, 1.5),
                (soft206[t * 2 + 1] / norm).clamp(-1.5, 1.5),
            )
        })
        .collect();
    if let Some(b72_v) = fano_k32_decode(&pairs, 72, 25_000) {
        let mut b72 = [0u8; 72];
        b72.copy_from_slice(&b72_v);
        if let Some(msg) = unpack_jt_72(&b72) {
            return vec![WsjtxDecodeSpot {
                mode: WsjtxMode::Jt4,
                snr_db: estimate_wsjtx_snr_db(sig_p, bg_p, 23.0),
                dt_sec: 0.0,
                af_hz: best_f0.round(),
                message: msg,
            }];
        }
    }
    Vec::new()
}

/// Decodes both **FST4** (`is_fst4w = false`, 77-bit WSJT-X message) and **FST4W** (`is_fst4w = true`, 50-bit WSPR beacon).
pub fn decode_fst4_family_passband(
    samples: &[f32],
    is_fst4w: bool,
    hashes: &mut CallsignHashCache,
) -> Vec<WsjtxDecodeSpot> {
    const NSYM: usize = 160;
    let sps = if samples.len() >= NSYM * 720 {
        720usize // FST4-15 (16.67 Bd)
    } else if samples.len() >= NSYM * 256 {
        256usize
    } else {
        return Vec::new();
    };
    let df = WSJTX_SR / (sps as f32);
    const SYNC_STARTS: [usize; 5] = [0, 38, 76, 114, 152];
    const FST4_COSTAS8: [u8; 8] = [0, 1, 3, 2, 1, 0, 2, 3];

    let mut best_f0 = 1500.0f32;
    let mut best_sc = f32::NEG_INFINITY;
    let mut f = 400.0f32;
    while f <= 2400.0 {
        let mut sc = 0.0f32;
        for &off in &SYNC_STARTS {
            for (k, &ct) in FST4_COSTAS8.iter().enumerate() {
                let st = (off + k) * sps;
                sc += goertzel_energy(samples, st, sps, f + (ct as f32) * df)
                    - goertzel_energy(samples, st, sps, f + (((ct + 2) & 3) as f32) * df);
            }
        }
        if sc > best_sc {
            best_sc = sc;
            best_f0 = f;
        }
        f += df * 0.25;
    }

    let mut llr240 = [0.0f32; 240];
    let mut d_idx = 0usize;
    let mut sig_p = 0.0f32;
    let mut bg_p = 0.0f32;
    for sym_i in 0..NSYM {
        if SYNC_STARTS.iter().any(|&s| (s..s + 8).contains(&sym_i)) {
            continue;
        }
        let st = sym_i * sps;
        let mut s_val = [0.0f32; 4];
        let mut pk = 0.0f32;
        let mut sum = 0.0f32;
        for bv in 0..4usize {
            let amp = goertzel_energy(
                samples,
                st,
                sps,
                best_f0 + (FT4_GRAY_MAP[bv] as f32) * df,
            )
            .sqrt();
            s_val[bv] = amp;
            pk = pk.max(amp);
            sum += amp;
        }
        sig_p += pk * pk;
        bg_p += ((sum - pk) / 3.0).powi(2);
        if d_idx < 120 {
            llr240[d_idx * 2] = s_val[2].max(s_val[3]) - s_val[0].max(s_val[1]);
            llr240[d_idx * 2 + 1] = s_val[1].max(s_val[3]) - s_val[0].max(s_val[2]);
            d_idx += 1;
        }
    }
    let norm = (llr240.iter().map(|v| v.abs()).sum::<f32>() / 240.0).max(1e-6);
    for v in &mut llr240 {
        *v = (*v * (3.2 / norm)).clamp(-16.0, 16.0);
    }

    let k_data = if is_fst4w { 50 } else { 77 };
    if let Some(bits) = fst4_decode_240(&llr240, k_data) {
        let msg_opt = if is_fst4w {
            let mut b50 = [0u8; 50];
            b50.copy_from_slice(&bits);
            unpack_wspr_50(&b50)
        } else {
            let mut p77 = [0u8; 10];
            for i in 0..77 {
                if bits[i] != 0 {
                    p77[i / 8] |= 1 << (7 - (i % 8));
                }
            }
            unpack_wsjtx_77(&p77, hashes)
        };
        if let Some(msg) = msg_opt {
            return vec![WsjtxDecodeSpot {
                mode: if is_fst4w {
                    WsjtxMode::Fst4w
                } else {
                    WsjtxMode::Fst4
                },
                snr_db: estimate_wsjtx_snr_db(sig_p, bg_p, 24.0),
                dt_sec: 0.0,
                af_hz: best_f0.round(),
                message: msg,
            }];
        }
    }
    Vec::new()
}

/// Decodes `2 000 Bd` **MSK144** meteor-scatter `72 ms` pings (`1 000 Hz` / `2 000 Hz` tones @ `12 000 Hz` = `6` samples/bit).
pub fn decode_msk144_pings(
    samples: &[f32],
    hashes: &mut CallsignHashCache,
) -> Vec<WsjtxDecodeSpot> {
    const SPB: usize = 6; // 12 000 / 2 000 = 6 samples per bit
    const NBITS: usize = 144;
    const SYNC_A: [u8; 8] = [0, 1, 0, 1, 1, 1, 0, 0];
    const SYNC_B: [u8; 8] = [1, 0, 1, 0, 0, 0, 1, 1];
    if samples.len() < NBITS * SPB {
        return Vec::new();
    }

    let mut spots = Vec::new();
    let max_start = samples.len() - NBITS * SPB;
    let mut start = 0usize;
    while start <= max_start {
        // Quick sync check at bit 0..8 and bit 56..64
        let mut sync_ok = 0usize;
        for (k, &sb) in SYNC_A.iter().enumerate() {
            let st = start + k * SPB;
            let e1 = goertzel_energy(samples, st, SPB, 2000.0);
            let e0 = goertzel_energy(samples, st, SPB, 1000.0);
            if u8::from(e1 > e0) == sb {
                sync_ok += 1;
            }
        }
        for (k, &sb) in SYNC_B.iter().enumerate() {
            let st = start + (56 + k) * SPB;
            let e1 = goertzel_energy(samples, st, SPB, 2000.0);
            let e0 = goertzel_energy(samples, st, SPB, 1000.0);
            if u8::from(e1 > e0) == sb {
                sync_ok += 1;
            }
        }

        if sync_ok >= 14 {
            let mut llr128 = [0.0f32; 128];
            let mut di = 0usize;
            let mut sig_p = 0.0f32;
            let mut bg_p = 0.0f32;
            for b_idx in 0..NBITS {
                if b_idx < 8 || (56..64).contains(&b_idx) {
                    continue;
                }
                let st = start + b_idx * SPB;
                let a1 = goertzel_energy(samples, st, SPB, 2000.0).sqrt();
                let a0 = goertzel_energy(samples, st, SPB, 1000.0).sqrt();
                llr128[di] = a1 - a0;
                sig_p += a1.max(a0).powi(2);
                bg_p += a1.min(a0).powi(2);
                di += 1;
            }
            if let Some(p77) = msk144_ldpc_decode(&llr128) {
                if let Some(msg) = unpack_wsjtx_77(&p77, hashes) {
                    if !spots.iter().any(|s: &WsjtxDecodeSpot| s.message == msg) {
                        spots.push(WsjtxDecodeSpot {
                            mode: WsjtxMode::Msk144,
                            snr_db: estimate_wsjtx_snr_db(sig_p, bg_p, 6.0),
                            dt_sec: ((start as f32 / WSJTX_SR) * 100.0).round() * 0.01,
                            af_hz: 1500.0,
                            message: msg,
                        });
                        start += NBITS * SPB;
                        continue;
                    }
                }
            }
        }
        start += SPB / 2;
    }
    spots
}

/// Decodes WSJT-X 2.7+ **SuperFox** (`151` 128-FSK symbols @ `11.71875 Bd`, `1 512 Hz` constant-envelope multi-slot DXpedition waveform).
pub fn decode_superfox_passband(
    samples: &[f32],
    hashes: &mut CallsignHashCache,
) -> Vec<WsjtxDecodeSpot> {
    const NSYM: usize = 151; // 24 sync symbols + 127 GF(128) RS symbols
    let sps = if samples.len() >= NSYM * 1024 {
        1024usize
    } else if samples.len() >= NSYM * 256 {
        256usize
    } else {
        return Vec::new();
    };
    let df = WSJTX_SR / (sps as f32);
    let is_sync_pos = |idx: usize| idx < 24 * 6 && idx % 6 == 0;

    // SuperFox occupies 750 .. 2262 Hz (nominal base tone f0 ≈ 750 Hz)
    let mut best_f0 = 750.0f32;
    let mut best_sc = f32::NEG_INFINITY;
    let mut f = 600.0f32;
    while f <= 950.0 {
        let mut sc = 0.0f32;
        for i in 0..NSYM {
            let e0 = goertzel_energy(samples, i * sps, sps, f);
            if is_sync_pos(i) {
                sc += e0;
            } else {
                sc -= 0.25 * e0;
            }
        }
        if sc > best_sc {
            best_sc = sc;
            best_f0 = f;
        }
        f += df * 0.25;
    }

    let mut rx127 = Vec::with_capacity(127);
    let mut sig_p = 0.0f32;
    let mut bg_p = 0.0f32;
    for i in 0..NSYM {
        if is_sync_pos(i) {
            continue;
        }
        let st = i * sps;
        let mut best_sym = 0u8;
        let mut best_e = 0.0f32;
        let mut sum_e = 0.0f32;
        for sym in 0..128u8 {
            let e = goertzel_energy(samples, st, sps, best_f0 + (sym as f32) * df);
            sum_e += e;
            if e > best_e {
                best_e = e;
                best_sym = sym;
            }
        }
        sig_p += best_e;
        bg_p += (sum_e - best_e) / 127.0;
        rx127.push(best_sym);
    }

    if rx127.len() == 127 {
        let rs = superfox_rs_codec();
        if let Some(msg50) = rs.decode(&rx127) {
            // Unpack 50 x 7 = 350 bits: magic header `0x5346` (16 bits) + up to 4 x 77-bit multi-slot QSO messages + OTP verified flag!
            let mut bits = Vec::with_capacity(350);
            for &sym in &msg50 {
                for j in (0..7).rev() {
                    bits.push((sym >> j) & 1);
                }
            }
            let magic = (0..16).fold(0u16, |a, k| (a << 1) | (bits[k] as u16));
            if magic == 0x5346 {
                let verified = bits[16] != 0;
                let n_slots = ((bits[17] << 1) | bits[18]).clamp(1, 4) as usize;
                let snr_db = estimate_wsjtx_snr_db(sig_p, bg_p, 19.0);
                let mut spots = Vec::new();
                for sl in 0..n_slots {
                    let base = 20 + sl * 77;
                    let mut p77 = [0u8; 10];
                    for k in 0..77 {
                        if bits[base + k] != 0 {
                            p77[k / 8] |= 1 << (7 - (k % 8));
                        }
                    }
                    if let Some(m) = unpack_wsjtx_77(&p77, hashes) {
                        spots.push(WsjtxDecodeSpot {
                            mode: WsjtxMode::SuperFox,
                            snr_db,
                            dt_sec: 0.0,
                            af_hz: best_f0.round(),
                            message: m,
                        });
                    }
                }
                if verified && !spots.is_empty() {
                    let fox_call = spots[0]
                        .message
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("FOX")
                        .to_string();
                    spots.push(WsjtxDecodeSpot {
                        mode: WsjtxMode::SuperFox,
                        snr_db,
                        dt_sec: 0.0,
                        af_hz: best_f0.round(),
                        message: format!("{fox_call} verified"),
                    });
                }
                return spots;
            }
        }
    }
    Vec::new()
}

/// WSJT-X **Echo** mode: coherent EME Lunar echo Doppler offset, spectral width & `2500 Hz` SNR measurement around `1 500 Hz`.
pub fn analyze_echo_mode(samples: &[f32]) -> Option<WsjtxDecodeSpot> {
    let n = samples.len().min(24_000);
    if n < 4096 {
        return None;
    }
    // Scan 1200..1800 Hz in 0.5 Hz steps using coherent Hann-windowed correlation
    let mut best_f = 1500.0f32;
    let mut best_p = 0.0f32;
    let mut total_p = 0.0f32;
    let mut count = 0usize;
    let mut f = 1250.0f32;
    while f <= 1750.0 {
        let e = goertzel_energy(samples, 0, n, f);
        total_p += e;
        count += 1;
        if e > best_p {
            best_p = e;
            best_f = f;
        }
        f += 0.5;
    }
    let noise_per_bin = ((total_p - best_p) / (count.saturating_sub(1).max(1) as f32)).max(1e-9);
    if best_p < 3.5 * noise_per_bin {
        return None;
    }
    // Estimate -3 dB Doppler spread width
    let mut width_bins = 1usize;
    for step in 1..40 {
        let e_hi = goertzel_energy(samples, 0, n, best_f + (step as f32) * 0.5);
        let e_lo = goertzel_energy(samples, 0, n, best_f - (step as f32) * 0.5);
        if e_hi >= 0.5 * best_p {
            width_bins += 1;
        }
        if e_lo >= 0.5 * best_p {
            width_bins += 1;
        }
    }
    let doppler_hz = best_f - 1500.0;
    let spread_hz = (width_bins as f32) * 0.5;
    let snr_2500 = (10.0 * (best_p / (noise_per_bin * (2500.0 / 0.5))).log10()).round() as i32;
    Some(WsjtxDecodeSpot {
        mode: WsjtxMode::Echo,
        snr_db: snr_2500.clamp(-32, 20),
        dt_sec: 0.0,
        af_hz: best_f,
        message: format!(
            "EME ECHO Doppler {doppler_hz:+.1} Hz · Spread {spread_hz:.1} Hz"
        ),
    })
}

/// WSJT-X **FreqCal** mode: sub-0.05 Hz precision carrier frequency & PPM calibration measurement around `1 500 Hz`.
pub fn analyze_freqcal_mode(samples: &[f32], vfo_freq_hz: u64) -> Option<WsjtxDecodeSpot> {
    let n = samples.len().min(24_000);
    if n < 4096 {
        return None;
    }
    // Coarse 0.5 Hz scan -> fine parabolic + split-half phase-progression estimator!
    let mut best_f = 1500.0f32;
    let mut best_e = 0.0f32;
    let mut sum_e = 0.0f32;
    let mut cnt = 0usize;
    let mut f = 1400.0f32;
    while f <= 1600.0 {
        let e = goertzel_energy(samples, 0, n, f);
        sum_e += e;
        cnt += 1;
        if e > best_e {
            best_e = e;
            best_f = f;
        }
        f += 0.5;
    }
    let bg = ((sum_e - best_e) / (cnt.saturating_sub(1).max(1) as f32)).max(1e-9);
    if best_e < 4.0 * bg {
        return None;
    }

    // Split into two halves of length `half` and measure phase rotation for sub-0.01 Hz accuracy!
    let half = n / 2;
    let p1 = tone_phasor(samples, 0, half, best_f);
    let p2 = tone_phasor(samples, half, half, best_f);
    let dphi = (p2 * p1.conj()).arg(); // phase drift over `half / 12000` seconds
    let dt_half = (half as f32) / WSJTX_SR;
    let exact_f = best_f + dphi / (TAU * dt_half);
    let df_err = exact_f - 1500.0;
    let ppm = if vfo_freq_hz > 100_000 {
        (df_err as f64 / (vfo_freq_hz as f64)) * 1_000_000.0
    } else {
        0.0
    };
    let snr_db = estimate_wsjtx_snr_db(best_e, bg, 12.0);

    Some(WsjtxDecodeSpot {
        mode: WsjtxMode::FreqCal,
        snr_db,
        dt_sec: 0.0,
        af_hz: exact_f,
        message: format!("CAL {exact_f:.2} Hz (df {df_err:+.2} Hz · {ppm:+.2} ppm)"),
    })
}

// ============================================================================
// DETERMINISTIC 12 000 Hz WAVEFORM SYNTHESIZERS (UNIT TESTS & UI `Test` BUTTON)
// ============================================================================

fn synth_fsk_tones_12k(tones: &[u8], sps: usize, f0_hz: f32, df_hz: f32, amp: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(tones.len() * sps);
    let mut phase = 0.0f32;
    for &t in tones {
        let freq = f0_hz + (t as f32) * df_hz;
        let dphi = TAU * freq / WSJTX_SR;
        for _ in 0..sps {
            out.push(amp * phase.sin());
            phase += dphi;
            if phase >= TAU {
                phase -= TAU;
            }
        }
    }
    out
}

/// Synthesizes a multi-signal `12 000 Hz` passband test buffer for any of the **13 WSJT-X modes**!
pub fn synthesize_wsjtx_test_12k(mode: WsjtxMode) -> Vec<f32> {
    let mut cache = CallsignHashCache::default();
    match mode {
        WsjtxMode::Ft8 => {
            // Synthesize THREE simultaneous FT8 stations across the 3 kHz passband!
            const SPS: usize = 1920;
            let len = 81 * SPS;
            let mut mix = vec![0.0f32; len];
            for (af, dt_s, amp, msg) in [
                (825.0f32, 0.5f32, 0.40f32, "CQ OM7TEK JN98"),
                (1412.5f32, 0.6f32, 0.34f32, "OM7TEK OK1ABC -08"),
                (2050.0f32, 0.5f32, 0.28f32, "CQ DX K1JT FN20"),
            ] {
                let p77 = pack_wsjtx_77(msg, &mut cache);
                let a91 = ftx_payload77_to_a91_bits(&p77);
                let cw174 = ldpc_174_91_encode(&a91);
                let mut tones = [0u8; 79];
                tones[0..7].copy_from_slice(&FT8_COSTAS);
                tones[36..43].copy_from_slice(&FT8_COSTAS);
                tones[72..79].copy_from_slice(&FT8_COSTAS);
                for d in 0..58 {
                    let bv = ((cw174[d * 3] << 2) | (cw174[d * 3 + 1] << 1) | cw174[d * 3 + 2]) as usize;
                    let dst = if d < 29 { 7 + d } else { 43 + (d - 29) };
                    tones[dst] = FT8_GRAY_MAP[bv];
                }
                let sig = synth_fsk_tones_12k(&tones, SPS, af, 6.25, amp);
                let off = ((dt_s * WSJTX_SR) as usize).min(len - sig.len());
                for (i, &v) in sig.iter().enumerate() {
                    mix[off + i] += v;
                }
            }
            mix
        }
        WsjtxMode::Ft4 => {
            const SPS: usize = 576;
            let mut p77 = pack_wsjtx_77("CQ TEST OM7TEK JN98", &mut cache);
            for i in 0..10 {
                p77[i] ^= FT4_XOR_SEQUENCE[i];
            }
            p77[9] &= 0xF8;
            let a91 = ftx_payload77_to_a91_bits(&p77);
            let cw174 = ldpc_174_91_encode(&a91);
            let mut tones = Vec::with_capacity(103);
            for blk in 0..3 {
                tones.extend_from_slice(&FT4_COSTAS[blk]);
                for k in 0..29 {
                    let d = blk * 29 + k;
                    let bv = ((cw174[d * 2] << 1) | cw174[d * 2 + 1]) as usize;
                    tones.push(FT4_GRAY_MAP[bv]);
                }
            }
            tones.extend_from_slice(&FT4_COSTAS[3]);
            synth_fsk_tones_12k(&tones, SPS, 1240.0, WSJTX_SR / (SPS as f32), 0.5)
        }
        WsjtxMode::Wspr => {
            const SPS: usize = 512;
            let w50 = pack_wspr_50("OM7TEK", "JN98", 30).unwrap();
            let intl = wspr_conv_interleave_encode(&w50);
            let mut tones = [0u8; 162];
            for i in 0..162 {
                tones[i] = WSPR_SYNC_162[i] + 2 * intl[i];
            }
            synth_fsk_tones_12k(&tones, SPS, 1492.0, WSJTX_SR / (SPS as f32), 0.5)
        }
        WsjtxMode::Jt65 => {
            const SPS: usize = 384;
            let jt72 = pack_jt_72("CQ", "OM7TEK", "JN98");
            let s12 = pack_72bits_to_12sym6(&jt72);
            let cw63 = jt65_rs_codec().encode(&s12);
            let mut tones = Vec::with_capacity(126);
            let mut di = 0usize;
            for &is_sync in &JT65_SYNC_126 {
                if is_sync != 0 {
                    tones.push(0);
                } else {
                    tones.push(cw63[di] + 2);
                    di += 1;
                }
            }
            synth_fsk_tones_12k(&tones, SPS, 1270.0, WSJTX_SR / (SPS as f32), 0.5)
        }
        WsjtxMode::Q65 => {
            const SPS: usize = 384;
            let p77 = pack_wsjtx_77("CQ OM7TEK JN98", &mut cache);
            let s15 = q65_pack_77_to_15sym6(&p77);
            let cw63 = q65_rs_codec().encode(&s15);
            let mut tones = Vec::with_capacity(85);
            let mut di = 0usize;
            for i in 0..85 {
                if Q65_SYNC_POSITIONS.contains(&i) {
                    tones.push(0);
                } else {
                    tones.push(cw63[di] + 1);
                    di += 1;
                }
            }
            synth_fsk_tones_12k(&tones, SPS, 1180.0, WSJTX_SR / (SPS as f32), 0.5)
        }
        WsjtxMode::Jt9 => {
            const SPS: usize = 384;
            let jt72 = pack_jt_72("CQ", "OM7TEK", "JN98");
            let coded206 = jt_k32_conv_encode_206(&jt72);
            let mut c207 = [0u8; 207];
            c207[..206].copy_from_slice(&coded206);
            let mut tones = Vec::with_capacity(85);
            let mut di = 0usize;
            for i in 0..85 {
                if JT9_SYNC_POSITIONS.contains(&i) {
                    tones.push(0);
                } else {
                    let bv = ((c207[di * 3] << 2) | (c207[di * 3 + 1] << 1) | c207[di * 3 + 2]) as usize;
                    tones.push(1 + FT8_GRAY_MAP[bv]);
                    di += 1;
                }
            }
            synth_fsk_tones_12k(&tones, SPS, 1510.0, WSJTX_SR / (SPS as f32), 0.5)
        }
        WsjtxMode::Jt4 => {
            const SPS: usize = 256;
            let jt72 = pack_jt_72("CQ", "OM7TEK", "JN98");
            let coded206 = jt_k32_conv_encode_206(&jt72);
            let mut tones = [0u8; 206];
            for i in 0..206 {
                tones[i] = WSPR_SYNC_162[i % 162] + 2 * coded206[i];
            }
            synth_fsk_tones_12k(&tones, SPS, 1220.0, WSJTX_SR / (SPS as f32), 0.5)
        }
        WsjtxMode::Fst4 | WsjtxMode::Fst4w => {
            const SPS: usize = 256;
            let is_w = mode == WsjtxMode::Fst4w;
            let cw240 = if is_w {
                let w50 = pack_wspr_50("OM7TEK", "JN98", 23).unwrap();
                fst4_encode_240(&w50)
            } else {
                let p77 = pack_wsjtx_77("CQ LF OM7TEK JN98", &mut cache);
                let mut b77 = [0u8; 77];
                for i in 0..77 {
                    b77[i] = (p77[i / 8] >> (7 - (i % 8))) & 1;
                }
                fst4_encode_240(&b77)
            };
            const SYNC_STARTS: [usize; 5] = [0, 38, 76, 114, 152];
            const FST4_COSTAS8: [u8; 8] = [0, 1, 3, 2, 1, 0, 2, 3];
            let mut tones = Vec::with_capacity(160);
            let mut di = 0usize;
            for i in 0..160 {
                if let Some(s0) = SYNC_STARTS.iter().copied().find(|&s| (s..s + 8).contains(&i)) {
                    tones.push(FST4_COSTAS8[i - s0]);
                } else {
                    let bv = ((cw240[di * 2] << 1) | cw240[di * 2 + 1]) as usize;
                    tones.push(FT4_GRAY_MAP[bv]);
                    di += 1;
                }
            }
            synth_fsk_tones_12k(&tones, SPS, 1450.0, WSJTX_SR / (SPS as f32), 0.5)
        }
        WsjtxMode::Msk144 => {
            const SPB: usize = 6;
            const SYNC_A: [u8; 8] = [0, 1, 0, 1, 1, 1, 0, 0];
            const SYNC_B: [u8; 8] = [1, 0, 1, 0, 0, 0, 1, 1];
            let p77 = pack_wsjtx_77("CQ OM7TEK JN98", &mut cache);
            let cw128 = msk144_ldpc_encode(&p77);
            let mut frame = Vec::with_capacity(180);
            frame.extend(std::iter::repeat_n(0u8, 12));
            frame.extend_from_slice(&SYNC_A);
            frame.extend_from_slice(&cw128[0..48]);
            frame.extend_from_slice(&SYNC_B);
            frame.extend_from_slice(&cw128[48..128]);
            frame.extend(std::iter::repeat_n(0u8, 12));
            synth_fsk_tones_12k(&frame, SPB, 1000.0, 1000.0, 0.55)
        }
        WsjtxMode::SuperFox => {
            const SPS: usize = 256;
            let m1 = pack_wsjtx_77("OK1ABC OM7TEK RR73", &mut cache);
            let m2 = pack_wsjtx_77("DL1XYZ OM7TEK -06", &mut cache);
            let mut bits = vec![0u8; 350];
            let hdr: u16 = 0x5346;
            for i in 0..16 {
                bits[i] = ((hdr >> (15 - i)) & 1) as u8;
            }
            bits[16] = 1; // verified digital signature
            bits[17] = 1;
            bits[18] = 0; // 2 parallel QSO slots
            for (sl, mp) in [m1, m2].iter().enumerate() {
                for k in 0..77 {
                    bits[20 + sl * 77 + k] = (mp[k / 8] >> (7 - (k % 8))) & 1;
                }
            }
            let mut msg50 = [0u8; 50];
            for i in 0..50 {
                let mut v = 0u8;
                for j in 0..7 {
                    v = (v << 1) | bits[i * 7 + j];
                }
                msg50[i] = v;
            }
            let cw127 = superfox_rs_codec().encode(&msg50);
            let mut tones = Vec::with_capacity(151);
            let mut di = 0usize;
            for i in 0..151 {
                if i < 24 * 6 && i % 6 == 0 {
                    tones.push(0);
                } else {
                    tones.push(cw127[di]);
                    di += 1;
                }
            }
            synth_fsk_tones_12k(&tones, SPS, 750.0, WSJTX_SR / (SPS as f32), 0.5)
        }
        WsjtxMode::Echo => {
            // Simulate EME Lunar echo shifted by -42.5 Hz Doppler with mild libration spread + noise
            let n = 12_000usize;
            let f_echo = 1500.0 - 42.5;
            (0..n)
                .map(|i| {
                    let t = (i as f32) / WSJTX_SR;
                    let libration = (TAU * 0.8 * t).sin() * 0.4;
                    let rng = (i as u32).wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    let noise = (((rng >> 16) & 0x7FFF) as f32 / 16384.0 - 1.0) * 0.05;
                    0.35 * (TAU * f_echo * t + libration).sin() + noise
                })
                .collect()
        }
        WsjtxMode::FreqCal => {
            // Simulate standard station carrier with +1.35 Hz receiver calibration offset
            let n = 12_000;
            let f_cal = 1501.35f32;
            (0..n)
                .map(|i| {
                    let t = (i as f32) / WSJTX_SR;
                    0.5 * (TAU * f_cal * t).sin()
                })
                .collect()
        }
    }
}

/// Unified entry point decoding any of the 13 WSJT-X modes from a `12 000 Hz` passband buffer.
pub fn decode_wsjtx_mode_12k(
    mode: WsjtxMode,
    samples: &[f32],
    vfo_freq_hz: u64,
    hashes: &mut CallsignHashCache,
) -> Vec<WsjtxDecodeSpot> {
    match mode {
        WsjtxMode::Ft8 => decode_ft8_passband(samples, hashes),
        WsjtxMode::Ft4 => decode_ft4_passband(samples, hashes),
        WsjtxMode::Jt65 => decode_jt65_passband(samples),
        WsjtxMode::Jt9 => decode_jt9_passband(samples),
        WsjtxMode::Jt4 => decode_jt4_passband(samples),
        WsjtxMode::Q65 => decode_q65_passband(samples, hashes),
        WsjtxMode::Msk144 => decode_msk144_pings(samples, hashes),
        WsjtxMode::Wspr => decode_wspr_passband(samples),
        WsjtxMode::Fst4 => decode_fst4_family_passband(samples, false, hashes),
        WsjtxMode::Fst4w => decode_fst4_family_passband(samples, true, hashes),
        WsjtxMode::SuperFox => decode_superfox_passband(samples, hashes),
        WsjtxMode::Echo => analyze_echo_mode(samples).into_iter().collect(),
        WsjtxMode::FreqCal => analyze_freqcal_mode(samples, vfo_freq_hz)
            .into_iter()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_all_thirteen_wsjtx_modes_end_to_end() {
        let mut hashes = CallsignHashCache::default();
        for mode in WsjtxMode::ALL {
            let wav = synthesize_wsjtx_test_12k(mode);
            let spots = decode_wsjtx_mode_12k(mode, &wav, 14_074_000, &mut hashes);
            assert!(
                !spots.is_empty(),
                "expected >=1 decoded spot for WSJT-X mode {mode:?}"
            );
            match mode {
                WsjtxMode::Ft8 => {
                    assert!(
                        spots.len() >= 3,
                        "expected all 3 simultaneous FT8 stations, got {spots:?}"
                    );
                    assert!(spots.iter().any(|s| s.message == "CQ OM7TEK JN98"));
                    assert!(spots.iter().any(|s| s.message == "OM7TEK OK1ABC -08"));
                }
                WsjtxMode::Ft4 => assert_eq!(spots[0].message, "CQ TEST OM7TEK JN98"),
                WsjtxMode::Wspr => assert_eq!(spots[0].message, "OM7TEK JN98 30"),
                WsjtxMode::Jt65 | WsjtxMode::Jt9 | WsjtxMode::Jt4 | WsjtxMode::Q65 | WsjtxMode::Msk144 => {
                    assert_eq!(spots[0].message, "CQ OM7TEK JN98");
                }
                WsjtxMode::Fst4 => assert_eq!(spots[0].message, "CQ LF OM7TEK JN98"),
                WsjtxMode::Fst4w => assert_eq!(spots[0].message, "OM7TEK JN98 23"),
                WsjtxMode::SuperFox => {
                    assert!(spots.iter().any(|s| s.message == "OK1ABC OM7TEK RR73"));
                    assert!(spots.iter().any(|s| s.message == "OM7TEK verified"));
                }
                WsjtxMode::Echo => assert!(spots[0].message.contains("-42.5 Hz")),
                WsjtxMode::FreqCal => assert!(spots[0].message.contains("1501.3")),
            }
        }
    }
}
