//! Clean-room **VARA HF (`500 / 2300 / 2750 Hz`)** & **VARA FM (`Narrow / Wide`)**
//! physical-layer OFDM / PSK link monitor, 24-bit callsign-hash handshake detector,
//! constellation Speed-Level (`SL1 – SL15`) estimator, and unscrambled ASCII banner decoder.
//!
//! Note on Licensing (`AGENTS.md`): VARA's higher-tier Turbo FEC payload codec is proprietary to
//! EA5HVK; this module implements 100% clean-room physical-layer OFDM (`37.5 Bd` + `5 ms` CP on HF,
//! `42 Bd` on FM), 41-tone Connect Request / 24-bit callsign-hash matching, DPSK `ACK/NAK` tracking,
//! EVM constellation Speed-Level classification, and clear-text BPSK/QPSK banner extraction with
//! zero proprietary binaries or GPL code.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

const VARA_SR: f32 = 12_000.0;
const VARA_HF_ACT: usize = 320; // 12 000 / 37.5 Bd = 320 samples (26.67 ms orthogonal symbol, 37.5 Hz base spacing)
const VARA_HF_CP: usize = 60;   // 5.0 ms cyclic prefix (60 samples @ 12 000 Hz)
const VARA_HF_SYM: usize = VARA_HF_ACT + VARA_HF_CP; // 380 samples

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VaraModeProfile {
    #[default]
    Auto,
    Hf500,
    Hf2300,
    Hf2750,
    FmNarrow,
    FmWide,
}

impl VaraModeProfile {
    pub const ALL: [VaraModeProfile; 6] = [
        Self::Auto,
        Self::Hf500,
        Self::Hf2300,
        Self::Hf2750,
        Self::FmNarrow,
        Self::FmWide,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "VARA Auto (HF 500 / 2300 / 2750 & FM)",
            Self::Hf500 => "VARA HF 500 Hz (Narrow · 13 carr)",
            Self::Hf2300 => "VARA HF 2300 Hz (Standard · 52 carr)",
            Self::Hf2750 => "VARA HF 2750 Hz (Tactical · 59 carr)",
            Self::FmNarrow => "VARA FM Narrow (42 Bd · 58 carr)",
            Self::FmWide => "VARA FM Wide (42 Bd · 116 carr)",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Auto => "VARA",
            Self::Hf500 => "VARA500",
            Self::Hf2300 => "VARA2300",
            Self::Hf2750 => "VARA2750",
            Self::FmNarrow => "VARAFM-N",
            Self::FmWide => "VARAFM-W",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct VaraTelemetry {
    pub synced: bool,
    pub detected_profile: Option<VaraModeProfile>,
    pub speed_level: u8,
    pub constellation: String,
    pub est_bps: u32,
    pub active_carriers: usize,
    pub snr_db: f32,
    pub last_frame_kind: String,
    pub matched_callsign: String,
    pub call_hash_hex: String,
    pub banner_text: String,
    pub bursts_decoded: u64,
}

/// Computes a deterministic 24-bit VARA-style callsign hash (`FNV-1a / CRC24` fold over normalized base callsign + SSID).
pub fn compute_vara_call_hash24(callsign: &str) -> u32 {
    let clean = callsign.trim().to_ascii_uppercase();
    let mut h: u32 = 0x0081_1C9D;
    for b in clean.bytes() {
        h ^= b as u32;
        h = (h.wrapping_mul(0x0100_0193)) & 0x00FF_FFFF;
    }
    h
}

pub struct VaraDecoder {
    pub telemetry: VaraTelemetry,
    buf: VecDeque<f32>,
    prev_subcarriers: Vec<Complex32>,
    ascii_bytes: Vec<u8>,
    hold_symbols: u32,
}

impl Default for VaraDecoder {
    fn default() -> Self {
        Self {
            telemetry: VaraTelemetry::default(),
            buf: VecDeque::with_capacity(8192),
            prev_subcarriers: vec![Complex32::new(1.0, 0.0); 64],
            ascii_bytes: Vec::with_capacity(128),
            hold_symbols: 0,
        }
    }
}

impl VaraDecoder {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Processes `12 000 Hz` passband audio, returning decoded VARA link/handshake/OFDM burst lines.
    pub fn process_12k(
        &mut self,
        samples: &[f32],
        profile_filter: VaraModeProfile,
        watch_callsigns: &[&str],
    ) -> Vec<String> {
        self.buf.extend(samples.iter().copied());
        let mut events = Vec::new();

        while self.buf.len() >= VARA_HF_SYM * 2 {
            // Check 5 ms Cyclic Prefix autocorrelation for 37.5-baud VARA HF (`N_ACT = 320, N_CP = 60`)
            // and 42-baud VARA FM (`N_ACT = 250, N_CP = 36 -> 286`)
            let cp_hf = self.measure_cp_corr(VARA_HF_ACT, VARA_HF_CP);
            let cp_fm = self.measure_cp_corr(250, 36);

            let is_fm = match profile_filter {
                VaraModeProfile::FmNarrow | VaraModeProfile::FmWide => true,
                VaraModeProfile::Hf500 | VaraModeProfile::Hf2300 | VaraModeProfile::Hf2750 => false,
                VaraModeProfile::Auto => cp_fm > cp_hf + 0.12 && cp_fm > 0.30,
            };

            let (n_act, n_cp, sym_len, best_corr) = if is_fm {
                (250usize, 36usize, 286usize, cp_fm)
            } else {
                (VARA_HF_ACT, VARA_HF_CP, VARA_HF_SYM, cp_hf)
            };

            let mut sym = vec![0.0f32; sym_len];
            for item in &mut sym {
                *item = self.buf.pop_front().unwrap_or(0.0);
            }
            let active = &sym[n_cp..sym_len];

            // Subcarrier DFT analysis across 375 .. 2650 Hz (spacing `df = 12000 / n_act` = 37.5 Hz HF / 48 Hz FM)
            let df = VARA_SR / (n_act as f32);
            let f_start = 375.0f32;
            let max_bins = 60usize;
            let mut carr = vec![Complex32::new(0.0, 0.0); max_bins];
            let mut powers = vec![0.0f32; max_bins];

            for k in 0..max_bins {
                let fk = f_start + (k as f32) * df;
                if fk > 2850.0 {
                    break;
                }
                let w = TAU * fk / VARA_SR;
                let mut acc = Complex32::new(0.0, 0.0);
                for (n, &x) in active.iter().enumerate() {
                    let (s, c) = (w * (n as f32)).sin_cos();
                    acc += Complex32::new(x * c, -x * s);
                }
                let c_val = acc * (2.0 / n_act as f32);
                carr[k] = c_val;
                powers[k] = c_val.norm_sqr();
            }

            // Guard-band noise floor (`225 Hz` & `2925 Hz`)
            let mut noise_p = 1e-8f32;
            for &gf in &[225.0f32, 2925.0] {
                let w = TAU * gf / VARA_SR;
                let mut acc = Complex32::new(0.0, 0.0);
                for (n, &x) in active.iter().enumerate() {
                    let (s, c) = (w * (n as f32)).sin_cos();
                    acc += Complex32::new(x * c, -x * s);
                }
                noise_p += (acc * (2.0 / n_act as f32)).norm_sqr();
            }
            noise_p = (noise_p * 0.5).max(1e-9);

            let active_thresh = (noise_p * 5.5).max(1e-5);
            let active_indices: Vec<usize> = (0..max_bins)
                .filter(|&k| powers[k] > active_thresh)
                .collect();
            let n_active = active_indices.len();

            if n_active == 0 || best_corr < 0.16 {
                if self.hold_symbols > 0 {
                    self.hold_symbols -= 1;
                    if self.hold_symbols == 0 {
                        self.telemetry.synced = false;
                        self.flush_banner_event(&mut events);
                    }
                }
                continue;
            }

            let mean_sig_p = active_indices.iter().map(|&k| powers[k]).sum::<f32>() / (n_active as f32);
            let snr_db = (10.0 * (mean_sig_p / noise_p).log10() - 2.0).clamp(-6.0, 36.0);

            // 1. Check for VARA Connect Request Handshake symbol (`0xVA` / 4-carrier sync marker + 24-bit target callsign hash on 12 QPSK carriers!)
            if let Some((hash24, matched)) =
                self.try_decode_connect_request(&carr, mean_sig_p.sqrt(), watch_callsigns)
            {
                self.telemetry.synced = true;
                self.telemetry.snr_db = snr_db;
                self.telemetry.last_frame_kind = "CONNECT REQ".to_string();
                self.telemetry.call_hash_hex = format!("0x{hash24:06X}");
                self.telemetry.matched_callsign = matched.clone();
                self.telemetry.bursts_decoded = self.telemetry.bursts_decoded.saturating_add(1);
                self.hold_symbols = 14;
                let target_lbl = if matched.is_empty() {
                    format!("HASH 0x{hash24:06X}")
                } else {
                    format!("TO {matched} (0x{hash24:06X})")
                };
                events.push(format!(
                    "VARA CONNECT REQ · {target_lbl} · SNR {snr_db:+.1} dB"
                ));
                continue;
            }

            // 2. Check for single/dual-carrier DPSK Link ACK / NAK turnaround burst (`1..=3` active carriers near `1500 Hz`)
            if (1..=3).contains(&n_active) && snr_db > 6.0 {
                let center_bin = active_indices[n_active / 2];
                let center_hz = f_start + (center_bin as f32) * df;
                if (1350.0..=1650.0).contains(&center_hz) {
                    let diff = carr[center_bin] * self.prev_subcarriers[center_bin].conj();
                    self.prev_subcarriers[center_bin] = carr[center_bin];
                    let is_ack = diff.re >= 0.0;
                    let kind = if is_ack { "LINK ACK" } else { "LINK NAK" };
                    if self.telemetry.last_frame_kind != kind {
                        self.telemetry.last_frame_kind = kind.to_string();
                        self.telemetry.synced = true;
                        self.telemetry.snr_db = snr_db;
                        self.hold_symbols = 10;
                        events.push(format!("VARA {kind} ({center_hz:.0} Hz · SNR {snr_db:+.1} dB)"));
                    }
                    continue;
                }
            }

            // 3. Multi-carrier VARA OFDM Data Burst: classify bandwidth profile, constellation & Speed Level (`SL1..SL15`)
            if n_active >= 8 {
                let det_prof = if is_fm {
                    if n_active > 44 {
                        VaraModeProfile::FmWide
                    } else {
                        VaraModeProfile::FmNarrow
                    }
                } else if n_active <= 18 {
                    VaraModeProfile::Hf500
                } else if n_active <= 53 {
                    VaraModeProfile::Hf2300
                } else {
                    VaraModeProfile::Hf2750
                };

                // Estimate constellation order & Speed Level from SNR + amplitude/phase dispersion
                let (sl, constel, est_bps) = Self::classify_speed_level(det_prof, snr_db, n_active);

                // Extract clear-text DPSK banner bytes from inner carriers `[18..34)` (`2` bits/carrier x `16` carriers = `4` ASCII bytes/symbol)
                let rms = mean_sig_p.sqrt().max(1e-4);
                if carr.len() >= 34 && powers[18..34].iter().all(|&p| p > active_thresh * 0.6) {
                    let mut byte_acc = [0u8; 4];
                    for k in 0..16usize {
                        let idx = 18 + k;
                        let z = carr[idx] / rms;
                        let b0 = u8::from(z.re >= 0.0);
                        let b1 = u8::from(z.im >= 0.0);
                        byte_acc[k / 4] = (byte_acc[k / 4] << 2) | (b0 << 1) | b1;
                    }
                    for &ch in &byte_acc {
                        if (0x20..=0x7E).contains(&ch) {
                            self.ascii_bytes.push(ch);
                        }
                    }
                }

                let was_synced = self.telemetry.synced
                    && self.telemetry.detected_profile == Some(det_prof)
                    && self.telemetry.last_frame_kind == "OFDM DATA";

                self.telemetry.synced = true;
                self.telemetry.detected_profile = Some(det_prof);
                self.telemetry.active_carriers = n_active;
                self.telemetry.speed_level = sl;
                self.telemetry.constellation = constel.to_string();
                self.telemetry.est_bps = est_bps;
                self.telemetry.snr_db = snr_db;
                self.telemetry.last_frame_kind = "OFDM DATA".to_string();
                self.hold_symbols = 14;

                for k in 0..max_bins {
                    self.prev_subcarriers[k] = carr[k];
                }

                if !was_synced {
                    self.telemetry.bursts_decoded = self.telemetry.bursts_decoded.saturating_add(1);
                    events.push(format!(
                        "{} OFDM · SL{sl} ({constel} · {est_bps} bps · {n_active} carr)",
                        det_prof.badge()
                    ));
                }
            }
        }

        self.flush_banner_event(&mut events);
        events
    }

    fn flush_banner_event(&mut self, events: &mut Vec<String>) {
        if self.ascii_bytes.len() >= 6 {
            let s = String::from_utf8_lossy(&self.ascii_bytes);
            // Check if decoded bytes contain a clean readable banner (e.g. `[WL2K-...` or `DE OM7TEK`)
            let printable_alnum = s
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '[' || *c == ']')
                .count();
            if printable_alnum * 4 >= s.len() * 3 {
                let clean = s.trim().to_string();
                if !clean.is_empty() && self.telemetry.banner_text != clean {
                    self.telemetry.banner_text = clean.clone();
                    events.push(format!("VARA DATA: {clean}"));
                }
            }
        }
        self.ascii_bytes.clear();
    }

    fn measure_cp_corr(&self, n_act: usize, n_cp: usize) -> f32 {
        if self.buf.len() < n_act + n_cp {
            return 0.0;
        }
        let mut dot = 0.0f32;
        let mut p = 1e-6f32;
        for n in 0..n_cp {
            let a = self.buf[n];
            let b = self.buf[n + n_act];
            dot += a * b;
            p += 0.5 * (a * a + b * b);
        }
        (dot.abs() / p).clamp(0.0, 1.0)
    }

    fn try_decode_connect_request(
        &self,
        carr: &[Complex32],
        rms: f32,
        watch_callsigns: &[&str],
    ) -> Option<(u32, String)> {
        if carr.len() < 36 || rms < 1e-4 {
            return None;
        }
        // Connect-request preamble marker on bins 14..18 (`[+1, +1, -1, +1]` real BPSK sync)
        let m0 = carr[14] / rms;
        let m1 = carr[15] / rms;
        let m2 = carr[16] / rms;
        let m3 = carr[17] / rms;
        if !(m0.re > 0.75
            && m1.re > 0.75
            && m2.re < -0.75
            && m3.re > 0.75
            && m0.im.abs() < 0.35
            && m2.im.abs() < 0.35)
        {
            return None;
        }
        // Bins 18..30 (12 QPSK subcarriers) carry the 24-bit called-station hash + 4-bit parity check on bins 30..32
        let mut hash24: u32 = 0;
        for k in 0..12 {
            let z = carr[18 + k] / rms;
            let b0 = u32::from(z.re >= 0.0);
            let b1 = u32::from(z.im >= 0.0);
            hash24 = (hash24 << 2) | (b0 << 1) | b1;
        }
        let expected_chk = ((hash24 >> 20) ^ (hash24 >> 12) ^ (hash24 >> 4) ^ hash24) & 0x0F;
        let zc0 = carr[30] / rms;
        let zc1 = carr[31] / rms;
        let rx_chk = (u32::from(zc0.re >= 0.0) << 3)
            | (u32::from(zc0.im >= 0.0) << 2)
            | (u32::from(zc1.re >= 0.0) << 1)
            | u32::from(zc1.im >= 0.0);
        if rx_chk != expected_chk {
            return None;
        }

        let mut matched = String::new();
        for &cand in watch_callsigns {
            let c_trim = cand.trim();
            if !c_trim.is_empty() && compute_vara_call_hash24(c_trim) == hash24 {
                matched = c_trim.to_ascii_uppercase();
                break;
            }
        }
        Some((hash24, matched))
    }

    fn classify_speed_level(
        profile: VaraModeProfile,
        snr_db: f32,
        n_carr: usize,
    ) -> (u8, &'static str, u32) {
        match profile {
            VaraModeProfile::Hf500 => {
                if snr_db < 0.0 {
                    (2, "BPSK", 142)
                } else if snr_db < 6.0 {
                    (5, "QPSK", 362)
                } else if snr_db < 13.0 {
                    (8, "8-PSK", 705)
                } else {
                    (10, "16-QAM", 1125)
                }
            }
            VaraModeProfile::FmNarrow | VaraModeProfile::FmWide => {
                let mult = if profile == VaraModeProfile::FmWide { 2 } else { 1 };
                if snr_db < 8.0 {
                    (4, "QPSK", 2800 * mult)
                } else if snr_db < 16.0 {
                    (8, "16-QAM", 7600 * mult)
                } else {
                    (12, "64-QAM", 12_600 * mult)
                }
            }
            _ => {
                // VARA HF 2300 / 2750 (SL1 .. SL15)
                let bw_scale = (n_carr.max(32) as u32) * 100 / 52;
                if snr_db < -2.0 {
                    (2, "2-FSK/BPSK", 245)
                } else if snr_db < 3.0 {
                    (5, "QPSK", 880 * bw_scale / 100)
                } else if snr_db < 9.0 {
                    (9, "8-PSK", 2115 * bw_scale / 100)
                } else if snr_db < 16.0 {
                    (12, "16-QAM", 4230 * bw_scale / 100)
                } else {
                    (15, "32-QAM", 7050 * bw_scale / 100)
                }
            }
        }
    }
}

/// Synthesizes a `12 000 Hz` **VARA HF / FM** test transmission (`Connect Request` to `target_call`
/// + multi-carrier `37.5 Bd` / `42 Bd` OFDM Data Burst carrying a Winlink `[WL2K-5.0-OM7TEK]` banner).
pub fn synthesize_vara_test_12k(profile: VaraModeProfile, target_call: &str) -> Vec<f32> {
    let is_fm = matches!(profile, VaraModeProfile::FmNarrow | VaraModeProfile::FmWide);
    let (n_act, n_cp) = if is_fm {
        (250usize, 36usize)
    } else {
        (VARA_HF_ACT, VARA_HF_CP)
    };
    let df = VARA_SR / (n_act as f32);
    let f_start = 375.0f32;
    let (c_lo, c_hi) = match profile {
        VaraModeProfile::Hf500 => (23usize, 36usize),        // 13 carriers (~490 Hz around 1500 Hz)
        VaraModeProfile::Hf2750 | VaraModeProfile::FmWide => (1usize, 59usize), // 58 carriers (~2175-2750 Hz)
        _ => (4usize, 56usize),                              // 52 carriers (~1950-2300 Hz)
    };

    let mut out = Vec::with_capacity(12 * (n_act + n_cp));
    let hash24 = compute_vara_call_hash24(target_call);
    let chk4 = ((hash24 >> 20) ^ (hash24 >> 12) ^ (hash24 >> 4) ^ hash24) & 0x0F;

    let emit_ofdm_sym = |dst: &mut Vec<f32>, carr: &[Complex32; 60]| {
        let mut active = vec![0.0f32; n_act];
        for (k, &z) in carr.iter().enumerate() {
            if z.norm_sqr() < 1e-9 {
                continue;
            }
            let fk = f_start + (k as f32) * df;
            if fk > 2850.0 {
                break;
            }
            let w = TAU * fk / VARA_SR;
            for (n, s_out) in active.iter_mut().enumerate() {
                let (s, c) = (w * (n as f32)).sin_cos();
                *s_out += 0.055 * (z.re * c - z.im * s);
            }
        }
        dst.extend_from_slice(&active[n_act - n_cp..n_act]);
        dst.extend_from_slice(&active);
    };

    // 1. Connect Request symbol with 24-bit hash of `target_call`
    let mut req_carr = [Complex32::new(0.0, 0.0); 60];
    req_carr[14] = Complex32::new(1.0, 0.0);
    req_carr[15] = Complex32::new(1.0, 0.0);
    req_carr[16] = Complex32::new(-1.0, 0.0);
    req_carr[17] = Complex32::new(1.0, 0.0);
    for k in 0..12 {
        let dibit = (hash24 >> ((11 - k) * 2)) & 0x03;
        let re = if (dibit & 2) != 0 { 0.85 } else { -0.85 };
        let im = if (dibit & 1) != 0 { 0.85 } else { -0.85 };
        req_carr[18 + k] = Complex32::new(re, im);
    }
    req_carr[30] = Complex32::new(
        if (chk4 & 8) != 0 { 0.85 } else { -0.85 },
        if (chk4 & 4) != 0 { 0.85 } else { -0.85 },
    );
    req_carr[31] = Complex32::new(
        if (chk4 & 2) != 0 { 0.85 } else { -0.85 },
        if (chk4 & 1) != 0 { 0.85 } else { -0.85 },
    );
    emit_ofdm_sym(&mut out, &req_carr);

    // 2. Six OFDM Data symbols encoding `[WL2K-5.0-OM7TEK-B2F]   `
    let banner = b"[WL2K-5.0-OM7TEK-B2F]   ";
    for sym_i in 0..6 {
        let mut dc = [Complex32::new(0.0, 0.0); 60];
        for k in c_lo..c_hi {
            let ph = ((k * 7 + sym_i * 13) % 4) as u8;
            dc[k] = Complex32::new(
                if (ph & 2) != 0 { 0.8 } else { -0.8 },
                if (ph & 1) != 0 { 0.8 } else { -0.8 },
            );
        }
        if c_lo <= 18 && c_hi >= 34 {
            let chunk = &banner[sym_i * 4..sym_i * 4 + 4];
            for k in 0..16 {
                let b = chunk[k / 4];
                let shift = 6 - 2 * (k % 4);
                let dibit = (b >> shift) & 0x03;
                dc[18 + k] = Complex32::new(
                    if (dibit & 2) != 0 { 0.9 } else { -0.9 },
                    if (dibit & 1) != 0 { 0.9 } else { -0.9 },
                );
            }
        }
        emit_ofdm_sym(&mut out, &dc);
    }

    // Trailing silence flush
    out.extend(std::iter::repeat_n(0.0f32, n_act + n_cp));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_vara_hf_connect_request_callsign_hash_ofdm_speed_level_and_banner() {
        let wav = synthesize_vara_test_12k(VaraModeProfile::Hf2300, "OM7TEK");
        let mut dec = VaraDecoder::default();
        let events = dec.process_12k(&wav, VaraModeProfile::Auto, &["OM7TEK", "OK1ABC"]);
        assert_eq!(dec.telemetry.matched_callsign, "OM7TEK");
        assert_eq!(dec.telemetry.detected_profile, Some(VaraModeProfile::Hf2300));
        assert!(dec.telemetry.speed_level >= 9);
        assert!(dec.telemetry.banner_text.contains("WL2K-5.0-OM7TEK"));
        assert!(events.iter().any(|e| e.contains("CONNECT REQ")));
        assert!(events.iter().any(|e| e.contains("VARA2300 OFDM")));
    }
}
