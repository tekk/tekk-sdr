//! IEC 62106 / EN 50067 & RDS2 FM Broadcast RDS (Radio Data System) 57 kHz BPSK decoder.
//!
//! Pipeline:
//!   1. Complex 57 kHz Costas NCO downconverter on WFM multiplex (`mpx`) signal
//!   2. Cascaded 2.4 kHz 2nd-order Butterworth I/Q low-pass filters + decimation to ~23.75 kHz
//!   3. Decision-directed BPSK Costas carrier recovery loop
//!   4. Half-bit (`1 / 2375 s`) biphase (Manchester) matched filter + Gardner timing recovery (`1187.5 bps`)
//!      with automatic half-symbol slip recovery
//!   5. Differential decoding (180° carrier-phase invariant)
//!   6. 26-bit block synchronization & CRC-10 (`g(x) = x^10 + x^8 + x^7 + x^5 + x^4 + x^3 + 1`)
//!      with Offset Words `A`, `B`, `C`, `C'`, `D` and 1- to 2-bit burst error correction
//!   7. Group 0A/0B (`PS` 8-char, `TP`, `TA`, `MS`, `DI`, `AF`), Group 1A (`ECC` & Language),
//!      Group 2A/2B (`RadioText` 64-char), Group 3A + ODA `0x6552` (`eRT` 128-byte UTF-8/UCS-2),
//!      and RDS2 Group 15A (`Long PS` 32-byte UTF-8), with full EN 50067 Annex E `G0`/`G1`/`G2`
//!      tables plus automatic `UTF-8` / `Windows-1250` / `ISO-8859-2` / `Windows-1252` decoding.

use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use super::filters::BiquadLowPass;

const RDS_CARRIER_HZ: f32 = 57_000.0;
const RDS_BITRATE_HZ: f32 = 1_187.5;

const OFFSET_A: u16 = 0x0FC;
const OFFSET_B: u16 = 0x198;
const OFFSET_C: u16 = 0x168;
const OFFSET_CP: u16 = 0x350;
const OFFSET_D: u16 = 0x1B4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RdsCharset {
    #[default]
    Auto,
    EbuLatin,
    Utf8,
    Windows1250,
    Iso8859_2,
    Windows1252,
}

impl RdsCharset {
    pub const ALL: [RdsCharset; 6] = [
        RdsCharset::Auto,
        RdsCharset::EbuLatin,
        RdsCharset::Utf8,
        RdsCharset::Windows1250,
        RdsCharset::Iso8859_2,
        RdsCharset::Windows1252,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RdsCharset::Auto => "Auto (EBU / UTF-8 / CE)",
            RdsCharset::EbuLatin => "EBU Latin (IEC 62106)",
            RdsCharset::Utf8 => "UTF-8 (RDS2 / Modern)",
            RdsCharset::Windows1250 => "Central EU (CP1250)",
            RdsCharset::Iso8859_2 => "Central EU (ISO-8859-2)",
            RdsCharset::Windows1252 => "Western EU (CP1252)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EbuTable {
    #[default]
    G0,
    G1,
    G2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockIdx {
    A = 0,
    B = 1,
    C = 2,
    D = 3,
}

impl BlockIdx {
    fn next(self) -> Self {
        match self {
            BlockIdx::A => BlockIdx::B,
            BlockIdx::B => BlockIdx::C,
            BlockIdx::C => BlockIdx::D,
            BlockIdx::D => BlockIdx::A,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RdsSnapshot {
    pub synced: bool,
    pub pi: Option<u16>,
    pub ps: String,
    #[serde(default)]
    pub long_ps: String,
    pub radiotext: String,
    #[serde(default)]
    pub detected_encoding: &'static str,
    pub pty: u8,
    pub pty_label: &'static str,
    pub tp: bool,
    pub ta: bool,
    pub music: bool,
    pub stereo_flag: bool,
    pub af_mhz: Vec<f32>,
    pub groups_decoded: u64,
}

impl RdsSnapshot {
    pub fn has_any_data(&self) -> bool {
        self.pi.is_some()
            || !self.ps.trim().is_empty()
            || !self.long_ps.trim().is_empty()
            || !self.radiotext.trim().is_empty()
    }

    pub fn display_ps(&self) -> &str {
        if !self.long_ps.trim().is_empty() {
            self.long_ps.trim()
        } else {
            self.ps.as_str()
        }
    }

    pub fn pi_hex(&self) -> Option<String> {
        self.pi.map(|v| format!("{v:04X}"))
    }
}

/// Computes the 10-bit RDS checkword remainder `(data16 * x^10) mod g(x)`
/// where `g(x) = x^10 + x^8 + x^7 + x^5 + x^4 + x^3 + 1` (`0x5B9`).
pub fn rds_crc10(data16: u16) -> u16 {
    const POLY: u32 = 0x5B9; // 11-bit polynomial: bit 10 + 0x1B9
    let mut reg: u32 = (data16 as u32) << 10;
    for bit in (10..26).rev() {
        if (reg & (1 << bit)) != 0 {
            reg ^= POLY << (bit - 10);
        }
    }
    (reg & 0x3FF) as u16
}

fn match_offset_exact(block26: u32) -> Option<BlockIdx> {
    let data16 = ((block26 >> 10) & 0xFFFF) as u16;
    let check10 = (block26 & 0x3FF) as u16;
    let diff = rds_crc10(data16) ^ check10;
    match diff {
        OFFSET_A => Some(BlockIdx::A),
        OFFSET_B => Some(BlockIdx::B),
        OFFSET_C | OFFSET_CP => Some(BlockIdx::C),
        OFFSET_D => Some(BlockIdx::D),
        _ => None,
    }
}

/// Precomputed 1-bit and 2-adjacent-bit burst error correction table (`syndrome10 -> 26-bit error mask`)
/// restricted to span <= 2 bits per Kopitz & Marks / IEC 62106 Annex B to prevent false byte corruption.
struct BurstCorrector {
    table: [u32; 1024],
}

impl Default for BurstCorrector {
    fn default() -> Self {
        let mut table = [0u32; 1024];
        // 2-adjacent-bit bursts first, then single-bit errors so weight-1 always wins
        for shift in 0..=24 {
            let err26 = 0b11u32 << shift;
            let syn = syndrome_of_26bit(err26) as usize;
            if syn != 0 {
                table[syn] = err26;
            }
        }
        for shift in 0..26 {
            let err26 = 1u32 << shift;
            let syn = syndrome_of_26bit(err26) as usize;
            if syn != 0 {
                table[syn] = err26;
            }
        }
        Self { table }
    }
}

fn syndrome_of_26bit(word26: u32) -> u16 {
    let data16 = ((word26 >> 10) & 0xFFFF) as u16;
    let check10 = (word26 & 0x3FF) as u16;
    rds_crc10(data16) ^ check10
}

pub struct RdsDecoder {
    configured_sr: f32,
    charset: RdsCharset,
    geo_central_eu: bool,
    detected_station_charset: Option<&'static str>,

    // 57 kHz Costas carrier NCO & 2.4 kHz matched LPFs
    nco_phase: f32,
    nco_freq_rad: f32,
    nco_center_rad: f32,
    lpf_i1: BiquadLowPass,
    lpf_q1: BiquadLowPass,
    lpf_i2: BiquadLowPass,
    lpf_q2: BiquadLowPass,

    // Decimation from IF (~240 kHz) to baseband (~23.75 kHz, ~20 samples/bit)
    decim_factor: usize,
    decim_counter: usize,
    bb_sr: f32,

    // Half-bit delay line & boxcar integrator for Manchester biphase decoding
    half_bit_len: usize,
    delay_buf: Vec<f32>,
    delay_pos: usize,
    integ_buf: Vec<f32>,
    integ_pos: usize,
    integ_sum: f32,

    // Symbol timing recovery (`1187.5 bps`)
    sym_phase: f32,
    sym_step: f32,
    prev_mid_sample: f32,
    prev_sym_sample: f32,
    sampled_mid: bool,
    mid_hold: f32,
    prev_raw_bit: u8,
    unsynced_bits: u32,

    // 26-bit block framing & error correction
    corrector: BurstCorrector,
    shift_reg: u32,
    in_sync: bool,
    expected_block: BlockIdx,
    bits_since_block: u8,
    good_blocks: u8,
    bad_blocks: u8,
    group_words: [u16; 4],
    group_valid_mask: u8,

    // Decoded station state & raw RDS byte buffers (preserving terminators, shift codes & UTF-8 bytes)
    pi_candidate: u16,
    pi_confirm: u8,
    ecc: Option<u8>,
    language_code: Option<u8>,

    ps_raw: [u8; 8],
    ps_received_mask: u8,
    ps_repertoire: [EbuTable; 8],
    ps_staging: [u8; 8],
    ps_seg_mask: u8,

    lps_raw: [u8; 32],
    lps_received_mask: u32,

    rt_raw: [u8; 64],
    rt_received_mask: u64,
    rt_repertoire: [EbuTable; 64],
    rt_ab_flag: Option<bool>,

    ert_group_code: Option<u8>,
    ert_is_ucs2: bool,
    ert_raw: [u8; 128],
    ert_received_mask: u128,

    af_codes: Vec<u8>,
    pub snapshot: RdsSnapshot,
}

#[allow(clippy::default_constructed_unit_structs)]
impl Default for RdsDecoder {
    fn default() -> Self {
        let mut dec = Self {
            configured_sr: 0.0,
            charset: RdsCharset::Auto,
            geo_central_eu: false,
            detected_station_charset: None,
            nco_phase: 0.0,
            nco_freq_rad: 0.0,
            nco_center_rad: 0.0,
            lpf_i1: BiquadLowPass::new(240_000.0, 2_400.0),
            lpf_q1: BiquadLowPass::new(240_000.0, 2_400.0),
            lpf_i2: BiquadLowPass::new(240_000.0, 2_400.0),
            lpf_q2: BiquadLowPass::new(240_000.0, 2_400.0),
            decim_factor: 10,
            decim_counter: 0,
            bb_sr: 24_000.0,
            half_bit_len: 10,
            delay_buf: vec![0.0; 10],
            delay_pos: 0,
            integ_buf: vec![0.0; 10],
            integ_pos: 0,
            integ_sum: 0.0,
            sym_phase: 0.0,
            sym_step: RDS_BITRATE_HZ / 24_000.0,
            prev_mid_sample: 0.0,
            prev_sym_sample: 0.0,
            sampled_mid: false,
            mid_hold: 0.0,
            prev_raw_bit: 0,
            unsynced_bits: 0,
            corrector: BurstCorrector::default(),
            shift_reg: 0,
            in_sync: false,
            expected_block: BlockIdx::A,
            bits_since_block: 0,
            good_blocks: 0,
            bad_blocks: 0,
            group_words: [0; 4],
            group_valid_mask: 0,
            pi_candidate: 0,
            pi_confirm: 0,
            ecc: None,
            language_code: None,
            ps_raw: [b' '; 8],
            ps_received_mask: 0,
            ps_repertoire: [EbuTable::G0; 8],
            ps_staging: [b' '; 8],
            ps_seg_mask: 0,
            lps_raw: [b' '; 32],
            lps_received_mask: 0,
            rt_raw: [b' '; 64],
            rt_received_mask: 0,
            rt_repertoire: [EbuTable::G0; 64],
            rt_ab_flag: None,
            ert_group_code: None,
            ert_is_ucs2: false,
            ert_raw: [b' '; 128],
            ert_received_mask: 0,
            af_codes: Vec::new(),
            snapshot: RdsSnapshot::default(),
        };
        dec.configure(240_000.0);
        dec
    }
}

impl RdsDecoder {
    pub fn reset_station(&mut self) {
        self.in_sync = false;
        self.shift_reg = 0;
        self.bits_since_block = 0;
        self.good_blocks = 0;
        self.bad_blocks = 0;
        self.group_valid_mask = 0;
        self.unsynced_bits = 0;
        self.pi_candidate = 0;
        self.pi_confirm = 0;
        self.ecc = None;
        self.language_code = None;
        self.detected_station_charset = None;
        self.ps_raw = [b' '; 8];
        self.ps_received_mask = 0;
        self.ps_repertoire = [EbuTable::G0; 8];
        self.ps_staging = [b' '; 8];
        self.ps_seg_mask = 0;
        self.lps_raw = [b' '; 32];
        self.lps_received_mask = 0;
        self.rt_raw = [b' '; 64];
        self.rt_received_mask = 0;
        self.rt_repertoire = [EbuTable::G0; 64];
        self.rt_ab_flag = None;
        self.ert_group_code = None;
        self.ert_is_ucs2 = false;
        self.ert_raw = [b' '; 128];
        self.ert_received_mask = 0;
        self.af_codes.clear();
        self.snapshot = RdsSnapshot::default();
    }

    /// Updates active RDS character-set preference and immediately re-decodes any buffered PS/RT bytes.
    pub fn set_charset(&mut self, charset: RdsCharset) {
        if self.charset != charset {
            self.charset = charset;
            self.refresh_decoded_strings();
        }
    }

    /// Supplies the receiver's geographic region hint so stations that omit Group 1A ECC
    /// still break single-byte CP1250/ISO-8859-2 vs CP1252 ties accurately.
    pub fn set_geo_central_eu(&mut self, is_central_eu: bool) {
        if self.geo_central_eu != is_central_eu {
            self.geo_central_eu = is_central_eu;
            self.refresh_decoded_strings();
        }
    }

    pub fn configure(&mut self, if_sample_rate: f32) {
        if (self.configured_sr - if_sample_rate).abs() < 1.0 {
            return;
        }
        self.configured_sr = if_sample_rate;
        if if_sample_rate < 125_000.0 {
            // 57 kHz subcarrier is above Nyquist below ~125 kHz IF rate
            return;
        }

        let w = TAU * RDS_CARRIER_HZ / if_sample_rate;
        self.nco_center_rad = w;
        self.nco_freq_rad = w;

        self.lpf_i1.configure(if_sample_rate, 2_400.0);
        self.lpf_q1.configure(if_sample_rate, 2_400.0);
        self.lpf_i2.configure(if_sample_rate, 2_400.0);
        self.lpf_q2.configure(if_sample_rate, 2_400.0);

        // Target ~23.75 kHz baseband rate (~20 samples per 1187.5 bps bit)
        let decim = ((if_sample_rate / 23_750.0).round() as usize).clamp(4, 24);
        self.decim_factor = decim;
        self.decim_counter = 0;
        self.bb_sr = if_sample_rate / (decim as f32);

        let half_len = ((self.bb_sr / (2.0 * RDS_BITRATE_HZ)).round() as usize).clamp(2, 64);
        self.half_bit_len = half_len;
        self.delay_buf.clear();
        self.delay_buf.resize(half_len, 0.0);
        self.delay_pos = 0;
        self.integ_buf.clear();
        self.integ_buf.resize(half_len, 0.0);
        self.integ_pos = 0;
        self.integ_sum = 0.0;

        self.sym_step = RDS_BITRATE_HZ / self.bb_sr;
        self.sym_phase = 0.0;
        self.sampled_mid = false;
    }

    #[inline]
    pub fn process_mpx_sample(&mut self, mpx: f32) {
        if self.configured_sr < 125_000.0 {
            return;
        }

        // 1. Mix 57 kHz RDS subcarrier to complex baseband
        let (sin_c, cos_c) = self.nco_phase.sin_cos();
        let raw_i = mpx * cos_c * 2.0;
        let raw_q = mpx * (-sin_c) * 2.0;

        let fi = self.lpf_i2.process(self.lpf_i1.process(raw_i));
        let fq = self.lpf_q2.process(self.lpf_q1.process(raw_q));

        self.nco_phase += self.nco_freq_rad;
        if self.nco_phase >= TAU {
            self.nco_phase -= TAU;
        } else if self.nco_phase < 0.0 {
            self.nco_phase += TAU;
        }

        self.decim_counter += 1;
        if self.decim_counter < self.decim_factor {
            return;
        }
        self.decim_counter = 0;

        // 2. Costas BPSK carrier loop update at ~24 kHz baseband
        let amp = (fi.abs() + fq.abs()).max(1e-4);
        let norm_i = fi / amp;
        let norm_q = fq / amp;
        let phase_err = norm_i.signum() * norm_q;

        let kp_bb = 0.045 / (self.decim_factor as f32);
        let ki_bb = 0.00035 / (self.decim_factor as f32);
        let max_pull = TAU * 65.0 / self.configured_sr;
        self.nco_freq_rad = (self.nco_freq_rad + ki_bb * phase_err)
            .clamp(self.nco_center_rad - max_pull, self.nco_center_rad + max_pull);
        self.nco_phase += kp_bb * phase_err * (self.decim_factor as f32);

        // 3. Half-bit boxcar matched integrator + Manchester difference `y(t) = int(t - Tb/2) - int(t)`
        let old_i = self.integ_buf[self.integ_pos];
        self.integ_buf[self.integ_pos] = fi;
        self.integ_pos = (self.integ_pos + 1) % self.half_bit_len;
        self.integ_sum += fi - old_i;
        let cur_half = self.integ_sum;

        let delayed_half = self.delay_buf[self.delay_pos];
        self.delay_buf[self.delay_pos] = cur_half;
        self.delay_pos = (self.delay_pos + 1) % self.half_bit_len;

        let biphase = delayed_half - cur_half;

        // 4. Gardner 1187.5 bps bit timing recovery
        let prev_phase = self.sym_phase;
        self.sym_phase += self.sym_step;

        if !self.sampled_mid && prev_phase < 0.5 && self.sym_phase >= 0.5 {
            self.mid_hold = biphase;
            self.sampled_mid = true;
        }

        if self.sym_phase >= 1.0 {
            self.sym_phase -= 1.0;
            self.sampled_mid = false;

            let sym = biphase;
            let s_cur = if sym >= 0.0 { 1.0f32 } else { -1.0f32 };
            let s_prev = if self.prev_sym_sample >= 0.0 {
                1.0f32
            } else {
                -1.0f32
            };
            let sym_mag = (sym.abs() + self.prev_sym_sample.abs()).max(1e-5);
            let gardner_err = ((self.mid_hold / sym_mag) * (s_prev - s_cur)).clamp(-1.0, 1.0);

            self.sym_phase = (self.sym_phase - 0.035 * gardner_err).clamp(-0.35, 0.95);
            self.prev_mid_sample = self.mid_hold;
            self.prev_sym_sample = sym;

            // 5. Differential decoding (180° Costas ambiguity invariant!)
            let raw_bit: u8 = if sym >= 0.0 { 1 } else { 0 };
            let diff_bit = raw_bit ^ self.prev_raw_bit;
            self.prev_raw_bit = raw_bit;

            self.push_decoded_bit(diff_bit);
        }
    }

    fn push_decoded_bit(&mut self, bit: u8) {
        self.shift_reg = ((self.shift_reg << 1) | (bit as u32)) & 0x03FF_FFFF;

        if !self.in_sync {
            self.unsynced_bits += 1;
            if let Some(found_idx) = match_offset_exact(self.shift_reg) {
                self.in_sync = true;
                self.unsynced_bits = 0;
                self.good_blocks = 1;
                self.bad_blocks = 0;
                self.bits_since_block = 0;
                let data16 = ((self.shift_reg >> 10) & 0xFFFF) as u16;
                self.accept_block(found_idx, data16);
                self.expected_block = found_idx.next();
            } else if self.unsynced_bits >= 130 {
                // Slip clock by half a bit period (`Tb / 2`) in case Gardner locked onto the mid-bit Manchester edge!
                self.unsynced_bits = 0;
                self.sym_phase = (self.sym_phase + 0.5).fract();
            }
            return;
        }

        self.bits_since_block += 1;
        if self.bits_since_block < 26 {
            return;
        }
        self.bits_since_block = 0;

        let expected = self.expected_block;
        self.expected_block = expected.next();

        if let Some(data16) = self.verify_or_correct_block(self.shift_reg, expected) {
            self.good_blocks = self.good_blocks.saturating_add(1);
            if self.good_blocks >= 4 {
                self.bad_blocks = 0;
                self.good_blocks = 0;
                self.snapshot.synced = true;
            }
            self.accept_block(expected, data16);
        } else {
            self.bad_blocks = self.bad_blocks.saturating_add(1);
            if expected == BlockIdx::A {
                self.group_valid_mask = 0;
            }
            if self.bad_blocks >= 18 {
                self.in_sync = false;
                self.snapshot.synced = false;
                self.bad_blocks = 0;
                self.good_blocks = 0;
                self.group_valid_mask = 0;
            }
        }
    }

    fn verify_or_correct_block(&self, block26: u32, expected: BlockIdx) -> Option<u16> {
        let offsets: &[u16] = match expected {
            BlockIdx::A => &[OFFSET_A],
            BlockIdx::B => &[OFFSET_B],
            BlockIdx::C => &[OFFSET_C, OFFSET_CP],
            BlockIdx::D => &[OFFSET_D],
        };

        let base_syn = syndrome_of_26bit(block26);
        for &off in offsets {
            let err_syn = base_syn ^ off;
            if err_syn == 0 {
                return Some(((block26 >> 10) & 0xFFFF) as u16);
            }
            let corr = self.corrector.table[err_syn as usize];
            if corr != 0 {
                let fixed = block26 ^ corr;
                if (syndrome_of_26bit(fixed) ^ off) == 0 {
                    return Some(((fixed >> 10) & 0xFFFF) as u16);
                }
            }
        }
        None
    }

    fn accept_block(&mut self, idx: BlockIdx, data16: u16) {
        match idx {
            BlockIdx::A => {
                self.group_words[0] = data16;
                self.group_valid_mask = 0b0001;
                self.record_pi(data16);
            }
            BlockIdx::B => {
                self.group_words[1] = data16;
                self.group_valid_mask |= 0b0010;
            }
            BlockIdx::C => {
                self.group_words[2] = data16;
                self.group_valid_mask |= 0b0100;
            }
            BlockIdx::D => {
                self.group_words[3] = data16;
                self.group_valid_mask |= 0b1000;
                if self.group_valid_mask == 0b1111 {
                    self.decode_complete_group(self.group_words);
                }
                self.group_valid_mask = 0;
            }
        }
    }

    fn record_pi(&mut self, pi: u16) {
        if pi == 0 {
            return;
        }
        if self.snapshot.pi == Some(pi) {
            return;
        }
        if self.pi_candidate == pi {
            self.pi_confirm = self.pi_confirm.saturating_add(1);
            if self.pi_confirm >= 2 {
                self.snapshot.pi = Some(pi);
                self.snapshot.synced = true;
                self.refresh_decoded_strings();
            }
        } else {
            self.pi_candidate = pi;
            self.pi_confirm = 1;
        }
    }

    /// Determines whether the station's RDS PI / Extended Country Code / Language belongs to
    /// Central/Eastern Europe (SK, CZ, PL, HU, SI, HR, RO, RS, BA), guiding `RdsCharset::Auto`
    /// tie-breaking between CP1250/ISO-8859-2 and Western CP1252.
    fn is_central_europe_station(&self) -> bool {
        if let Some(lang) = self.language_code {
            // EN 50067 Annex J: 4=Croatian, 6=Czech, 25=Lithuanian, 26=Latvian, 27=Hungarian, 32=Polish, 34=Romanian, 36=Serbian, 37=Slovak, 38=Slovene
            if matches!(lang, 4 | 6 | 25 | 26 | 27 | 32 | 34 | 36 | 37 | 38) {
                return true;
            }
            // 7=Danish, 8=German, 9=English, 10=Spanish, 14=Finnish, 15=French, 21=Italian, 29=Dutch, 30=Norwegian, 33=Portuguese, 39=Swedish
            if matches!(lang, 7 | 8 | 9 | 10 | 14 | 15 | 21 | 29 | 30 | 33 | 39) {
                return false;
            }
        }
        let pi_cc = self.snapshot.pi.map(|p| ((p >> 12) & 0x0F) as u8).unwrap_or(0);
        match (self.ecc, pi_cc) {
            // ECC 0xE2: 2=CZ, 3=PL, 5=SK, E=RS
            (Some(0xE2), 2 | 3 | 5 | 0xE) => true,
            // ECC 0xE0: B=HU
            (Some(0xE0), 0xB) => true,
            // ECC 0xE3: C=HR
            (Some(0xE3), 0xC) => true,
            // ECC 0xE4: 9=SI, F=BA
            (Some(0xE4), 9 | 0xF) => true,
            // ECC 0xE1: E=RO
            (Some(0xE1), 0xE) => true,
            (Some(_), _) => false,
            // Before Group 1A ECC arrives: PI nibbles 2 (CZ), 3 (PL), 5 (SK), B (HU) are Central EU;
            // nibbles A (Austria ORF), 1/D (Germany), F (France) default Western EU even near borders.
            (None, 2 | 3 | 5 | 0xB) => true,
            (None, 0xA | 0xD | 0x1 | 0xF) => false,
            (None, _) => self.geo_central_eu,
        }
    }

    fn decode_complete_group(&mut self, w: [u16; 4]) {
        self.snapshot.synced = true;
        self.snapshot.groups_decoded = self.snapshot.groups_decoded.saturating_add(1);
        self.record_pi(w[0]);

        let b = w[1];
        let group_type = ((b >> 12) & 0x0F) as u8;
        let version_b = ((b >> 11) & 1) != 0;
        let tp = ((b >> 10) & 1) != 0;
        let pty = ((b >> 5) & 0x1F) as u8;
        let group_code_5b = ((b >> 11) & 0x1F) as u8;

        self.snapshot.tp = tp;
        self.snapshot.pty = pty;
        self.snapshot.pty_label = pty_name_rds(pty);

        // Check if this group was dynamically mapped to ODA eRT (Enhanced RadioText 0x6552)
        if self.ert_group_code == Some(group_code_5b) && !version_b {
            let seg = (b & 0x1F) as usize;
            let pos = seg * 4;
            if pos + 4 <= 128 {
                let raw = [
                    (w[2] >> 8) as u8,
                    (w[2] & 0xFF) as u8,
                    (w[3] >> 8) as u8,
                    (w[3] & 0xFF) as u8,
                ];
                if seg == 0
                    && (self.ert_received_mask & 0x0F) == 0x0F
                    && self.ert_raw[0..4] != raw
                {
                    self.ert_raw = [b' '; 128];
                    self.ert_received_mask = 0;
                }
                self.ert_raw[pos..pos + 4].copy_from_slice(&raw);
                self.ert_received_mask |= 0x0Fu128 << pos;
                self.refresh_decoded_strings();
            }
            return;
        }

        match (group_type, version_b) {
            // Group 0A / 0B: Basic tuning & 8-char Program Service (PS) name
            (0, is_0b) => {
                let ta = ((b >> 4) & 1) != 0;
                let ms = ((b >> 3) & 1) != 0;
                let di_bit = ((b >> 2) & 1) != 0;
                let seg = (b & 0x03) as usize;

                self.snapshot.ta = ta;
                self.snapshot.music = ms;
                if seg == 3 {
                    self.snapshot.stereo_flag = di_bit;
                }

                if !is_0b {
                    self.extract_af_pair((w[2] >> 8) as u8, (w[2] & 0xFF) as u8);
                }

                let raw0 = (w[3] >> 8) as u8;
                let raw1 = (w[3] & 0xFF) as u8;
                let pos = seg * 2;

                if let Some(tbl) = match_ebu_shift_pair(raw0, raw1) {
                    for slot in &mut self.ps_repertoire[pos..8] {
                        *slot = tbl;
                    }
                } else {
                    self.ps_staging[pos] = raw0;
                    self.ps_staging[pos + 1] = raw1;
                    self.ps_seg_mask |= 1 << seg;

                    if self.ps_seg_mask == 0x0F {
                        self.ps_raw = self.ps_staging;
                        self.ps_received_mask = 0xFF;
                        self.ps_seg_mask = 0;
                    } else if self.ps_received_mask != 0xFF {
                        self.ps_raw[pos] = raw0;
                        self.ps_raw[pos + 1] = raw1;
                        self.ps_received_mask |= 0b11u8 << pos;
                    }
                }
                self.refresh_decoded_strings();
            }

            // Group 1A: Slow Labelling Codes (Extended Country Code ECC & Language Code)
            (1, false) => {
                let variant = ((w[2] >> 12) & 0x07) as u8;
                let low_byte = (w[2] & 0xFF) as u8;
                match variant {
                    0 if low_byte != 0 => {
                        if self.ecc != Some(low_byte) {
                            self.ecc = Some(low_byte);
                            self.refresh_decoded_strings();
                        }
                    }
                    3 => {
                        if self.language_code != Some(low_byte) {
                            self.language_code = Some(low_byte);
                            self.refresh_decoded_strings();
                        }
                    }
                    _ => {}
                }
            }

            // Group 2A: 64-byte RadioText (4 bytes per group across C & D)
            (2, false) => {
                let ab = ((b >> 4) & 1) != 0;
                if self.rt_ab_flag != Some(ab) {
                    self.rt_raw = [b' '; 64];
                    self.rt_received_mask = 0;
                    self.rt_repertoire = [EbuTable::G0; 64];
                    self.rt_ab_flag = Some(ab);
                }
                let seg = (b & 0x0F) as usize;
                let pos = seg * 4;
                let c0 = (w[2] >> 8) as u8;
                let c1 = (w[2] & 0xFF) as u8;
                let d0 = (w[3] >> 8) as u8;
                let d1 = (w[3] & 0xFF) as u8;
                self.apply_rt_pair(pos, c0, c1);
                self.apply_rt_pair(pos + 2, d0, d1);
                self.refresh_decoded_strings();
            }

            // Group 2B: 32-byte RadioText (2 bytes per group in D)
            (2, true) => {
                let ab = ((b >> 4) & 1) != 0;
                if self.rt_ab_flag != Some(ab) {
                    self.rt_raw = [b' '; 64];
                    self.rt_received_mask = 0;
                    self.rt_repertoire = [EbuTable::G0; 64];
                    self.rt_ab_flag = Some(ab);
                }
                let seg = (b & 0x0F) as usize;
                let pos = seg * 2;
                let d0 = (w[3] >> 8) as u8;
                let d1 = (w[3] & 0xFF) as u8;
                self.apply_rt_pair(pos, d0, d1);
                self.refresh_decoded_strings();
            }

            // Group 3A: Open Data Applications (ODA) directory — detect eRT (`0x6552`)
            (3, false) => {
                let target_group = (b & 0x1F) as u8;
                let aid = w[3];
                if aid == 0x6552 && target_group >= 4 {
                    // Per IEC 62106-2 / RDS Forum SPB 490 (eRT 0x6552): bit 0 == 1 is UTF-8, bit 0 == 0 is UCS-2
                    let is_ucs2 = (w[2] & 1) == 0;
                    if self.ert_group_code != Some(target_group) || self.ert_is_ucs2 != is_ucs2 {
                        self.ert_group_code = Some(target_group);
                        self.ert_is_ucs2 = is_ucs2;
                        self.ert_raw = [b' '; 128];
                        self.ert_received_mask = 0;
                    }
                }
            }

            // RDS2 Group 15A: 32-byte UTF-8 Long Program Service Name (Long PS)
            (15, false) => {
                let seg = (b & 0x07) as usize;
                let pos = seg * 4;
                let raw = [
                    (w[2] >> 8) as u8,
                    (w[2] & 0xFF) as u8,
                    (w[3] >> 8) as u8,
                    (w[3] & 0xFF) as u8,
                ];
                if seg == 0
                    && (self.lps_received_mask & 0x0F) == 0x0F
                    && self.lps_raw[0..4] != raw
                {
                    self.lps_raw = [b' '; 32];
                    self.lps_received_mask = 0;
                }
                self.lps_raw[pos..pos + 4].copy_from_slice(&raw);
                self.lps_received_mask |= 0x0Fu32 << pos;
                self.refresh_decoded_strings();
            }

            _ => {}
        }
    }

    fn apply_rt_pair(&mut self, pos: usize, b0: u8, b1: u8) {
        if pos + 1 >= 64 {
            return;
        }
        if let Some(tbl) = match_ebu_shift_pair(b0, b1) {
            for slot in &mut self.rt_repertoire[pos..64] {
                *slot = tbl;
            }
            return;
        }
        self.rt_raw[pos] = b0;
        self.rt_raw[pos + 1] = b1;
        self.rt_received_mask |= 0b11u64 << pos;
    }

    fn refresh_decoded_strings(&mut self) {
        let central_eu = self.is_central_europe_station();
        let mut active_enc: &'static str = "";

        // 1. Decode RadioText / eRT FIRST so rich 64/128-byte multi-word context establishes
        //    the station encoder's character set for 8-byte PS tie-breaking.
        if self.ert_received_mask != 0 {
            let (ert_str, enc) = if self.ert_is_ucs2 {
                // Safeguard against encoders that leave Group 3A oda_message == 0 while sending UTF-8 eRT:
                let limit = effective_terminated_len(&self.ert_raw, self.ert_received_mask);
                let has_bom = (self.ert_received_mask & 0b11) == 0b11
                    && matches!((self.ert_raw[0], self.ert_raw[1]), (0xFE, 0xFF) | (0xFF, 0xFE));
                let has_zero_byte = (0..limit)
                    .any(|i| ((self.ert_received_mask >> i) & 1) != 0 && self.ert_raw[i] == 0);
                let utf8_probe = if !has_bom && !has_zero_byte && limit >= 2 {
                    try_decode_utf8_spans(&self.ert_raw, self.ert_received_mask, limit)
                } else {
                    None
                };
                if let Some((u8s, _)) = utf8_probe.filter(|(s, _)| {
                    s.chars().filter(|c| c.is_ascii_alphabetic()).count() >= 2
                }) {
                    (u8s.trim_end().to_string(), "UTF-8")
                } else {
                    (
                        decode_ucs2_field(&self.ert_raw, self.ert_received_mask)
                            .trim_end()
                            .to_string(),
                        "UCS-2",
                    )
                }
            } else {
                let (s, e) = decode_rds_field_with_hint(
                    &self.ert_raw,
                    self.ert_received_mask,
                    &[EbuTable::G0; 128],
                    RdsCharset::Utf8,
                    central_eu,
                    None,
                );
                (s.trim_end().to_string(), e)
            };
            if !ert_str.is_empty() {
                self.snapshot.radiotext = ert_str;
                active_enc = enc;
            }
        } else if self.rt_received_mask != 0 {
            let (rt_str, enc) = decode_rds_field_with_hint(
                &self.rt_raw,
                self.rt_received_mask as u128,
                &self.rt_repertoire,
                self.charset,
                central_eu,
                self.detected_station_charset,
            );
            self.snapshot.radiotext = rt_str.trim_end().to_string();
            if enc != "ASCII" {
                self.detected_station_charset = Some(enc);
                active_enc = enc;
            } else if active_enc.is_empty() {
                active_enc = enc;
            }
        }

        // 2. Decode RDS2 Group 15A 32-byte UTF-8 Long PS
        if self.lps_received_mask != 0 {
            let (lps_str, _) = decode_rds_field_with_hint(
                &self.lps_raw,
                self.lps_received_mask as u128,
                &[EbuTable::G0; 32],
                RdsCharset::Utf8,
                central_eu,
                None,
            );
            self.snapshot.long_ps = lps_str.trim_end().to_string();
            if !self.snapshot.long_ps.is_empty() && (active_enc.is_empty() || active_enc == "ASCII") {
                active_enc = "UTF-8";
            }
        }

        // 3. Decode 8-byte Group 0A/0B PS with station-level charset hint
        if self.ps_received_mask != 0 {
            let (ps_str, enc) = decode_rds_field_with_hint(
                &self.ps_raw,
                self.ps_received_mask as u128,
                &self.ps_repertoire,
                self.charset,
                central_eu,
                self.detected_station_charset,
            );
            self.snapshot.ps = ps_str;
            if enc != "ASCII" {
                if self.detected_station_charset.is_none() {
                    self.detected_station_charset = Some(enc);
                }
                if active_enc.is_empty() || active_enc == "ASCII" {
                    active_enc = enc;
                }
            } else if active_enc.is_empty() {
                active_enc = enc;
            }
        }

        self.snapshot.detected_encoding = active_enc;
    }

    fn extract_af_pair(&mut self, b0: u8, b1: u8) {
        for code in [b0, b1] {
            if (1..=204).contains(&code)
                && !self.af_codes.contains(&code)
                && self.af_codes.len() < 12
            {
                self.af_codes.push(code);
                self.af_codes.sort_unstable();
                self.snapshot.af_mhz = self
                    .af_codes
                    .iter()
                    .map(|&c| 87.5 + (c as f32) * 0.1)
                    .collect();
            }
        }
    }
}

/// Detects EN 50067 Annex E two-byte code-table switching sequences:
/// - `[0x0F, 0x0F]` (SI, SI) -> `G0` (Table E.1 Default Latin)
/// - `[0x0E, 0x0E]` (SO, SO) -> `G1` (Table E.2 Slovak/Central-EU/Cyrillic/Greek)
/// - `[0x1B, 0x6E]` (ESC, n / LS2) -> `G2` (Table E.3 Arabic/Hebrew/Cyrillic/Greek)
fn match_ebu_shift_pair(b0: u8, b1: u8) -> Option<EbuTable> {
    match (b0, b1) {
        (0x0F, 0x0F) => Some(EbuTable::G0),
        (0x0E, 0x0E) => Some(EbuTable::G1),
        (0x1B, 0x6E) | (0x1B, 0x6F) => Some(EbuTable::G2),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Complete Verified Character Tables (`0x80..=0xFF`)
// ---------------------------------------------------------------------------

/// EN 50067:1998 / IEC 62106 Annex E Table E.1 (`G0` — Default Latin-based repertoire).
const EBU_G0_UPPER: [char; 128] = [
    'á', 'à', 'é', 'è', 'í', 'ì', 'ó', 'ò', 'ú', 'ù', 'Ñ', 'Ç', 'Ş', 'β', '¡', 'Ĳ',
    'â', 'ä', 'ê', 'ë', 'î', 'ï', 'ô', 'ö', 'û', 'ü', 'ñ', 'ç', 'ş', 'ǧ', 'ı', 'ĳ',
    'ª', 'α', '©', '‰', 'Ǧ', 'ě', 'ň', 'ő', 'π', '€', '£', '$', '←', '↑', '→', '↓',
    'º', '¹', '²', '³', '±', 'İ', 'ń', 'ű', 'µ', '¿', '÷', '°', '¼', '½', '¾', '§',
    'Á', 'À', 'É', 'È', 'Í', 'Ì', 'Ó', 'Ò', 'Ú', 'Ù', 'Ř', 'Č', 'Š', 'Ž', 'Ð', 'Ŀ',
    'Â', 'Ä', 'Ê', 'Ë', 'Î', 'Ï', 'Ô', 'Ö', 'Û', 'Ü', 'ř', 'č', 'š', 'ž', 'đ', 'ŀ',
    'Ã', 'Å', 'Æ', 'Œ', 'ŷ', 'Ý', 'Õ', 'Ø', 'Þ', 'Ŋ', 'Ŕ', 'Ć', 'Ś', 'Ź', 'Ŧ', 'ð',
    'ã', 'å', 'æ', 'œ', 'ŵ', 'ý', 'õ', 'ø', 'þ', 'ŋ', 'ŕ', 'ć', 'ś', 'ź', 'ŧ', ' ',
];

/// EN 50067:1998 / IEC 62106 Annex E Table E.2 (`G1` — Slovak `ľ`, `ť`, `ď`, Central-EU, Cyrillic & Greek).
const EBU_G1_UPPER: [char; 128] = [
    'á', 'à', 'é', 'è', 'í', 'ì', 'ó', 'ò', 'ú', 'ù', 'Ñ', 'Ç', 'Ş', 'β', '¡', 'Ĳ',
    'â', 'ä', 'ê', 'ë', 'î', 'ï', 'ô', 'ö', 'û', 'ü', 'ñ', 'ç', 'ş', 'ǧ', 'ı', 'ĳ',
    'ª', 'ľ', '©', '‰', 'ǎ', 'ě', 'ň', 'ő', 'ť', '€', '£', '$', '←', '↑', '→', '↓',
    'º', '¹', '²', '³', '±', 'İ', 'ń', 'ű', 'ţ', '¿', '÷', '°', '¼', '½', '¾', '§',
    'Є', 'Я', 'Б', 'Ч', 'Д', 'Э', 'Ф', 'Ѓ', 'Ъ', 'И', 'Ж', 'Ќ', 'Л', 'Ћ', 'Ђ', 'Ы',
    'ý', 'Љ', 'ď', 'Ш', 'Ц', 'Ю', 'Щ', 'Њ', 'Џ', 'Й', 'З', 'č', 'š', 'ž', 'đ', 'ć',
    'Π', 'α', 'β', 'ψ', 'δ', 'ε', 'φ', 'γ', 'η', 'ι', 'Σ', 'χ', 'λ', 'μ', 'ν', 'ω',
    'π', 'Ω', 'ρ', 'σ', 'τ', 'ξ', 'Θ', 'Γ', 'Ξ', 'υ', 'ζ', 'ς', 'Λ', 'Ψ', 'Δ', ' ',
];

/// EN 50067:1998 / IEC 62106 Annex E Table E.3 (`G2` — Supplementary Arabic, Hebrew, Cyrillic & Greek).
const EBU_G2_UPPER: [char; 128] = [
    'ب', 'ت', 'ة', 'ث', 'ج', 'ح', 'خ', 'د', 'ذ', 'ر', 'ز', 'س', 'ش', 'ص', 'ض', 'ط',
    'ظ', 'ع', 'غ', 'ف', 'ق', 'ك', 'ل', 'م', 'ن', 'ه', 'و', 'ي', '←', '↑', '→', '↓',
    'א', 'ב', 'ג', 'ד', 'ה', 'ו', 'ז', 'ח', 'ט', 'י', 'כ', 'ך', 'ל', 'מ', 'ם', 'נ',
    'ן', 'ס', 'ע', 'פ', 'ף', 'צ', 'ץ', 'ץ', 'ר', 'ש', 'ת', '°', '¼', '½', '¾', '§',
    'Є', 'Я', 'Б', 'Ч', 'Д', 'Э', 'Ф', 'Ѓ', 'Ъ', 'И', 'Ж', 'Ќ', 'Л', 'Ћ', 'Ђ', 'Ы',
    'ý', 'Љ', 'ď', 'Ш', 'Ц', 'Ю', 'Щ', 'Њ', 'Џ', 'Й', 'З', 'č', 'š', 'ž', 'đ', 'ć',
    'Π', 'α', 'β', 'ψ', 'δ', 'ε', 'φ', 'γ', 'η', 'ι', 'Σ', 'χ', 'λ', 'μ', 'ν', 'ω',
    'π', 'Ω', 'ρ', 'σ', 'τ', 'ξ', 'Θ', 'Γ', 'Ξ', 'υ', 'ζ', 'ς', 'Λ', 'Ψ', 'Δ', ' ',
];

/// Central European Windows-1250 (`0x80..=0xFF`, used by many SK/CZ/PL/HU studio RDS playout feeds).
const CP1250_UPPER: [char; 128] = [
    '€', ' ', '‚', ' ', '„', '…', '†', '‡', ' ', '‰', 'Š', '‹', 'Ś', 'Ť', 'Ž', 'Ź',
    ' ', '‘', '’', '“', '”', '•', '–', '—', ' ', '™', 'š', '›', 'ś', 'ť', 'ž', 'ź',
    ' ', 'ˇ', '˘', 'Ł', '¤', 'Ą', '¦', '§', '¨', '©', 'Ş', '«', '¬', '-', '®', 'Ż',
    '°', '±', '˛', 'ł', '´', 'µ', '¶', '·', '¸', 'ą', 'ş', '»', 'Ľ', '˝', 'ľ', 'ż',
    'Ŕ', 'Á', 'Â', 'Ă', 'Ä', 'Ĺ', 'Ć', 'Ç', 'Č', 'É', 'Ę', 'Ë', 'Ě', 'Í', 'Î', 'Ď',
    'Đ', 'Ń', 'Ň', 'Ó', 'Ô', 'Ő', 'Ö', '×', 'Ř', 'Ů', 'Ú', 'Ű', 'Ü', 'Ý', 'Ţ', 'ß',
    'ŕ', 'á', 'â', 'ă', 'ä', 'ĺ', 'ć', 'ç', 'č', 'é', 'ę', 'ë', 'ě', 'í', 'î', 'ď',
    'đ', 'ń', 'ň', 'ó', 'ô', 'ő', 'ö', '÷', 'ř', 'ů', 'ú', 'ű', 'ü', 'ý', 'ţ', '˙',
];

/// Central European ISO-8859-2 / Latin-2 (`0x80..=0xFF`).
const ISO8859_2_UPPER: [char; 128] = [
    ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ',
    ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ',
    ' ', 'Ą', '˘', 'Ł', '¤', 'Ľ', 'Ś', '§', '¨', 'Š', 'Ş', 'Ť', 'Ź', '-', 'Ž', 'Ż',
    '°', 'ą', '˛', 'ł', '´', 'ľ', 'ś', 'ˇ', '¸', 'š', 'ş', 'ť', 'ź', '˝', 'ž', 'ż',
    'Ŕ', 'Á', 'Â', 'Ă', 'Ä', 'Ĺ', 'Ć', 'Ç', 'Č', 'É', 'Ę', 'Ë', 'Ě', 'Í', 'Î', 'Ď',
    'Đ', 'Ń', 'Ň', 'Ó', 'Ô', 'Ő', 'Ö', '×', 'Ř', 'Ů', 'Ú', 'Ű', 'Ü', 'Ý', 'Ţ', 'ß',
    'ŕ', 'á', 'â', 'ă', 'ä', 'ĺ', 'ć', 'ç', 'č', 'é', 'ę', 'ë', 'ě', 'í', 'î', 'ď',
    'đ', 'ń', 'ň', 'ó', 'ô', 'ő', 'ö', '÷', 'ř', 'ů', 'ú', 'ű', 'ü', 'ý', 'ţ', '˙',
];

/// Western European Windows-1252 / ISO-8859-1 (`0x80..=0xFF`).
const CP1252_UPPER: [char; 128] = [
    '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ',
    ' ', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ', 'ž', 'Ÿ',
    ' ', '¡', '¢', '£', '¤', '¥', '¦', '§', '¨', '©', 'ª', '«', '¬', '-', '®', '¯',
    '°', '±', '²', '³', '´', 'µ', '¶', '·', '¸', '¹', 'º', '»', '¼', '½', '¾', '¿',
    'À', 'Á', 'Â', 'Ã', 'Ä', 'Å', 'Æ', 'Ç', 'È', 'É', 'Ê', 'Ë', 'Ì', 'Í', 'Î', 'Ï',
    'Ð', 'Ñ', 'Ò', 'Ó', 'Ô', 'Õ', 'Ö', '×', 'Ø', 'Ù', 'Ú', 'Û', 'Ü', 'Ý', 'Þ', 'ß',
    'à', 'á', 'â', 'ã', 'ä', 'å', 'æ', 'ç', 'è', 'é', 'ê', 'ë', 'ì', 'í', 'î', 'ï',
    'ð', 'ñ', 'ò', 'ó', 'ô', 'õ', 'ö', '÷', 'ø', 'ù', 'ú', 'û', 'ü', 'ý', 'þ', 'ÿ',
];

/// Finds the effective message length up to the first received `0x0D` (CR terminator) or `0x00`.
fn effective_terminated_len(raw: &[u8], received_mask: u128) -> usize {
    for (i, &b) in raw.iter().enumerate() {
        if ((received_mask >> i) & 1) != 0 && (b == 0x0D || b == 0x00) {
            return i;
        }
    }
    raw.len()
}

/// Attempts to decode contiguous received byte spans as UTF-8, gracefully handling unreceived
/// 4-byte Group 2A segment boundaries so multi-byte characters straddling a not-yet-received
/// segment never trigger temporary mojibake flicker.
///
/// Returns `Some((decoded_string, has_multibyte_utf8))` if all received spans are valid UTF-8.
fn try_decode_utf8_spans(raw: &[u8], received_mask: u128, limit: usize) -> Option<(String, bool)> {
    let mut out = String::with_capacity(limit);
    let mut has_multibyte = false;
    let mut i = 0usize;

    while i < limit {
        if ((received_mask >> i) & 1) == 0 {
            out.push(' ');
            i += 1;
            continue;
        }

        let run_start = i;
        while i < limit && ((received_mask >> i) & 1) != 0 {
            i += 1;
        }
        let run_end = i;

        let mut s = run_start;
        let mut e = run_end;

        // If the byte immediately before this run has not been received yet, skip up to 3 orphan
        // leading UTF-8 continuation bytes (`10xxxxxx`) whose lead byte is still in the prior segment.
        if run_start > 0 && ((received_mask >> (run_start - 1)) & 1) == 0 {
            let mut skipped = 0usize;
            while s < e && skipped < 3 && (raw[s] & 0xC0) == 0x80 {
                s += 1;
                skipped += 1;
            }
            if skipped > 0 {
                out.push(' ');
            }
        }

        // If the byte immediately after this run has not been received yet, trim an incomplete
        // trailing multi-byte UTF-8 sequence (`110xxxxx` / `1110xxxx` / `11110xxx`) at the right edge.
        if run_end < limit && ((received_mask >> run_end) & 1) == 0 && e > s {
            for back in 1..=3usize.min(e - s) {
                let b = raw[e - back];
                if (b & 0x80) == 0 {
                    break;
                }
                if (b & 0xC0) == 0xC0 {
                    let needed = if (b & 0xE0) == 0xC0 {
                        2
                    } else if (b & 0xF0) == 0xE0 {
                        3
                    } else if (b & 0xF8) == 0xF0 {
                        4
                    } else {
                        0
                    };
                    if needed > back {
                        e -= back;
                    }
                    break;
                }
            }
        }

        let slice = &raw[s..e];
        let text = std::str::from_utf8(slice).ok()?;
        for ch in text.chars() {
            let cp = ch as u32;
            // Reject C1 control range (U+0080..=U+009F) which indicates single-byte EBU G0 (`0x80..0x9F` via Latin-1) or invalid text
            if (0x80..=0x9F).contains(&cp) {
                return None;
            }
            if cp >= 0x80 {
                has_multibyte = true;
            }
            match ch {
                '\n' | '\x0B' | '\t' => out.push(' '),
                '\u{00AD}' | '\x1F' => {}
                c if (c as u32) < 0x20 => out.push(' '),
                c => out.push(c),
            }
        }
    }

    Some((out, has_multibyte))
}

fn decode_ebu_with_repertoire(
    raw: &[u8],
    received_mask: u128,
    repertoire: &[EbuTable],
    limit: usize,
) -> String {
    let mut out = String::with_capacity(limit);
    let mut inline_override: Option<EbuTable> = None;
    let mut idx = 0usize;

    while idx < limit {
        if ((received_mask >> idx) & 1) == 0 {
            out.push(' ');
            idx += 1;
            continue;
        }
        let b = raw[idx];

        // Support inline control-code table switches as well as pair-addressed repertoire switches
        if b == 0x0F {
            inline_override = Some(EbuTable::G0);
            idx += 1;
            continue;
        } else if b == 0x0E {
            inline_override = Some(EbuTable::G1);
            idx += 1;
            continue;
        } else if b == 0x1B && idx + 1 < limit && ((received_mask >> (idx + 1)) & 1) != 0 {
            if raw[idx + 1] == 0x6E || raw[idx + 1] == 0x6F {
                inline_override = Some(EbuTable::G2);
                idx += 2;
                continue;
            }
        }

        let ch = match b {
            0x0A | 0x0B | 0x09 => ' ',
            0x1F => '-',
            0x00..=0x1F | 0x7F => ' ',
            0x20..=0x7E => b as char,
            0x80..=0xFF => {
                let tbl = inline_override
                    .or_else(|| repertoire.get(idx).copied())
                    .unwrap_or(EbuTable::G0);
                let hi = (b - 0x80) as usize;
                match tbl {
                    EbuTable::G0 => EBU_G0_UPPER[hi],
                    EbuTable::G1 => EBU_G1_UPPER[hi],
                    EbuTable::G2 => EBU_G2_UPPER[hi],
                }
            }
        };
        out.push(ch);
        idx += 1;
    }
    out
}

fn decode_single_byte_table(
    raw: &[u8],
    received_mask: u128,
    limit: usize,
    upper_table: &[char; 128],
) -> String {
    let mut out = String::with_capacity(limit);
    for (idx, &b) in raw.iter().take(limit).enumerate() {
        if ((received_mask >> idx) & 1) == 0 {
            out.push(' ');
            continue;
        }
        let ch = match b {
            0x0A | 0x0B | 0x09 => ' ',
            0x00..=0x1F | 0x7F => ' ',
            0x20..=0x7E => b as char,
            0x80..=0xFF => upper_table[(b - 0x80) as usize],
        };
        out.push(ch);
    }
    out
}

fn decode_ucs2_field(raw: &[u8], received_mask: u128) -> String {
    let mut u16s = Vec::with_capacity(raw.len() / 2);
    let mut idx = 0usize;
    // Detect optional BOM (0xFEFF BE or 0xFFFE LE); default per IEC 62106 eRT is big-endian UCS-2
    let mut little_endian = false;
    if raw.len() >= 2 && (received_mask & 0b11) == 0b11 {
        if raw[0] == 0xFF && raw[1] == 0xFE {
            little_endian = true;
            idx = 2;
        } else if raw[0] == 0xFE && raw[1] == 0xFF {
            idx = 2;
        }
    }

    while idx + 1 < raw.len() {
        let pair_mask = (received_mask >> idx) & 0b11;
        if pair_mask != 0b11 {
            u16s.push(b' ' as u16);
            idx += 2;
            continue;
        }
        let code = if little_endian {
            u16::from_le_bytes([raw[idx], raw[idx + 1]])
        } else {
            u16::from_be_bytes([raw[idx], raw[idx + 1]])
        };
        if code == 0x000D || code == 0x0000 {
            break;
        }
        u16s.push(if code < 0x0020 { b' ' as u16 } else { code });
        idx += 2;
    }

    String::from_utf16_lossy(&u16s)
}

fn is_latin_vowel(c: char) -> bool {
    matches!(
        c,
        'a' | 'e' | 'i' | 'o' | 'u' | 'y'
            | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ă' | 'ą'
            | 'é' | 'è' | 'ê' | 'ë' | 'ě' | 'ę'
            | 'í' | 'ì' | 'î' | 'ï'
            | 'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ő'
            | 'ú' | 'ù' | 'û' | 'ü' | 'ů' | 'ű'
            | 'ý' | 'ÿ' | 'æ' | 'œ'
            | 'A' | 'E' | 'I' | 'O' | 'U' | 'Y'
            | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' | 'Ă' | 'Ą'
            | 'É' | 'È' | 'Ê' | 'Ë' | 'Ě' | 'Ę'
            | 'Í' | 'Ì' | 'Î' | 'Ï'
            | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ø' | 'Ő'
            | 'Ú' | 'Ù' | 'Û' | 'Ü' | 'Ů' | 'Ű'
            | 'Ý' | 'Ÿ' | 'Æ' | 'Œ'
    )
}

fn is_latin_consonant(c: char) -> bool {
    c.is_alphabetic() && !is_latin_vowel(c)
}

fn is_rare_ebu_g0_symbol(c: char) -> bool {
    matches!(
        c,
        'ǧ' | 'Ǧ' | 'ı' | 'İ' | 'Þ' | 'þ' | 'ð' | 'Ŋ' | 'ŋ' | 'ŵ' | 'ŷ' | 'Ŧ' | 'ŧ' | 'Ŀ'
            | 'ŀ' | 'Ĳ' | 'ĳ' | 'β' | 'α' | 'π' | 'µ' | '±' | '¹' | '²' | '³' | '¼' | '½'
            | '¾' | '←' | '↑' | '→' | '↓' | 'ª' | 'º' | '‰'
    )
}

fn score_raw_byte_table_validity(
    tag: &str,
    raw: &[u8],
    received_mask: u128,
    limit: usize,
) -> i32 {
    let mut penalty = 0i32;
    for (i, &b) in raw.iter().take(limit).enumerate() {
        if ((received_mask >> i) & 1) == 0 || b < 0x80 {
            continue;
        }
        match tag {
            // ISO-8859-2 has no printable characters in C1 control range 0x80..=0x9F
            "ISO-8859-2" if (0x80..=0x9F).contains(&b) => penalty -= 40,
            // Windows-1250 undefined holes
            "CP1250" if matches!(b, 0x81 | 0x83 | 0x88 | 0x90 | 0x98) => penalty -= 40,
            // Windows-1252 undefined holes
            "CP1252" if matches!(b, 0x81 | 0x8D | 0x8F | 0x90 | 0x9D) => penalty -= 40,
            // EBU G0 0xFF is a blank space
            "EBU" if b == 0xFF => penalty -= 20,
            _ => {}
        }
    }
    penalty
}

/// Scores natural European word orthography so `RdsCharset::Auto` cleanly distinguishes standard
/// IEC 62106 EBU G0 from raw Windows-1250 / ISO-8859-2 / Windows-1252 transmitter feeds.
fn score_decoded_orthography(s: &str, central_eu: bool, baseline_bonus: i32) -> i32 {
    let mut score = baseline_bonus;
    let chars: Vec<char> = s.chars().collect();

    for (i, &ch) in chars.iter().enumerate() {
        if (ch as u32) < 0x80 {
            continue;
        }
        let prev_c = if i > 0 { chars[i - 1] } else { ' ' };
        let next_c = if i + 1 < chars.len() { chars[i + 1] } else { ' ' };
        let in_word = prev_c.is_alphabetic() || next_c.is_alphabetic();

        if ch == '\u{FFFD}' || (ch as u32) < 0x20 {
            score -= 15;
            continue;
        }
        if !ch.is_alphabetic() {
            if in_word {
                // Non-letter symbol/arrow/inverted-punctuation inside a word (e.g. `¡ilina`, `→ilina`, `¼udová`, `R‘dio`)
                score -= 10;
            }
            continue;
        }
        if is_rare_ebu_g0_symbol(ch) {
            score -= 8;
        }
        if central_eu
            && matches!(
                ch,
                'Ñ' | 'ñ' | 'Ç' | 'ç' | 'Ş' | 'ş' | 'Å' | 'å' | 'Æ' | 'æ' | 'Ø' | 'ø'
                    | 'Œ' | 'œ' | 'À' | 'à' | 'È' | 'è' | 'Ì' | 'ì' | 'Ò' | 'ò' | 'Ù' | 'ù'
                    | 'Ã' | 'ã' | 'Õ' | 'õ'
            )
        {
            score -= 7;
        }

        // Slovak syllabic 'ŕ'/'ĺ' (EBU 0xFA collides with CP1250/Latin-2/Latin-1 'ú'):
        // real Slovak 'ŕ'/'ĺ' only occurs strictly between two consonants (`vŕba`, `stĺp`), never word-initially (`ŕdolie` vs `údolie`).
        if matches!(ch, 'ŕ' | 'ĺ' | 'Ŕ' | 'Ĺ') {
            if is_latin_consonant(prev_c) && is_latin_consonant(next_c) {
                score += 2;
            } else {
                score -= 10;
            }
        }

        // False-EBU 'ź'/'ś'/'ć' (EBU 0xFD='ź' collides with CP1250/Latin-2/Latin-1 'ý'; 0xFC='ś' with 'ü'):
        // in Slovak/Czech `dobrý`, `nový`, `ťažký`, `každý`, `výlet`, false EBU produces consonant + `ź` not followed by a vowel.
        // Polish `bądź` (`prev == 'd'`), `późno` (after vowel), and `źródło` (word-initial) remain unpenalized.
        if matches!(ch, 'ź' | 'Ź')
            && is_latin_consonant(prev_c)
            && !matches!(prev_c, 'd' | 'D')
            && !is_latin_vowel(next_c)
        {
            score -= 7;
        }
        if matches!(ch, 'ś' | 'ć')
            && is_latin_consonant(prev_c)
            && is_latin_consonant(next_c)
        {
            score -= 6;
        }

        // Word-initial 'Ú'/'ú' immediately before another vowel (`Úeský`, `Úas` from CP1250/Latin-2 `0xC8='Č'`)
        if !prev_c.is_alphabetic() && matches!(ch, 'Ú' | 'ú') && is_latin_vowel(next_c) {
            score -= 8;
        }

        // Western-EU / German 'Ö' vs false-EBU 'Ô' (`0xD6` in `"Ö3"`, `"Österreich"`):
        if !central_eu {
            if ch == 'Ô' && (next_c.is_ascii_digit() || matches!(next_c, 's' | 'S')) {
                score -= 5;
            } else if ch == 'Ö' && (next_c.is_ascii_digit() || matches!(next_c, 's' | 'S')) {
                score += 2;
            }
        }

        // Vowel vs 3-consonant collision check (e.g. `München` vs `Mśnchen`, `dobrý` vs `dobrź`)
        if !matches!(ch, 'ŕ' | 'ĺ' | 'Ŕ' | 'Ĺ')
            && is_latin_consonant(prev_c)
            && is_latin_consonant(ch)
            && is_latin_consonant(next_c)
        {
            score -= 4;
        } else if is_latin_consonant(prev_c) && is_latin_vowel(ch) && is_latin_consonant(next_c) {
            score += 2;
        } else if is_latin_consonant(prev_c) && is_latin_vowel(ch) && !next_c.is_alphabetic() {
            score += 1;
        }

        // Intra-word case consistency (e.g. rejects `RÅdio`, `bolŹ`, `KULTřRA`, `ěudová`)
        if prev_c.is_lowercase() && ch.is_uppercase() {
            score -= 8;
        } else if prev_c.is_uppercase() && next_c.is_uppercase() && ch.is_lowercase() {
            score -= 8;
        } else if prev_c.is_uppercase() && next_c.is_lowercase() && ch.is_uppercase() {
            score -= 6;
        } else if ch.is_lowercase() && (prev_c.is_alphabetic() || next_c.is_lowercase()) {
            score += 3;
        } else if ch.is_uppercase() && !prev_c.is_alphabetic() && next_c.is_lowercase() {
            score += 3;
        } else if ch.is_uppercase() && (prev_c.is_uppercase() || next_c.is_uppercase()) {
            score += 2;
        }
    }

    score
}

/// Decodes a raw RDS text buffer (`PS`, `Long PS`, `RadioText`, or `eRT`) using the configured
/// `RdsCharset`, returning `(decoded_string, encoding_badge)`.
pub fn decode_rds_bytes_with_charset(
    raw: &[u8],
    charset: RdsCharset,
    central_eu: bool,
) -> (String, &'static str) {
    let mask = if raw.len() >= 128 {
        u128::MAX
    } else {
        (1u128 << raw.len()) - 1
    };
    let rep = vec![EbuTable::G0; raw.len()];
    decode_rds_field(raw, mask, &rep, charset, central_eu)
}

fn decode_rds_field(
    raw: &[u8],
    received_mask: u128,
    repertoire: &[EbuTable],
    charset: RdsCharset,
    central_eu: bool,
) -> (String, &'static str) {
    decode_rds_field_with_hint(raw, received_mask, repertoire, charset, central_eu, None)
}

fn decode_rds_field_with_hint(
    raw: &[u8],
    received_mask: u128,
    repertoire: &[EbuTable],
    charset: RdsCharset,
    central_eu: bool,
    preferred_encoding: Option<&'static str>,
) -> (String, &'static str) {
    let limit = effective_terminated_len(raw, received_mask);
    if limit == 0 {
        return (String::new(), "ASCII");
    }

    let has_high_byte = (0..limit).any(|i| ((received_mask >> i) & 1) != 0 && raw[i] >= 0x80);
    let has_ebu_shift = repertoire.iter().take(limit).any(|&t| t != EbuTable::G0)
        || (0..limit).any(|i| {
            ((received_mask >> i) & 1) != 0 && matches!(raw[i], 0x0E | 0x0F | 0x1B)
        });

    match charset {
        RdsCharset::EbuLatin => (
            decode_ebu_with_repertoire(raw, received_mask, repertoire, limit),
            "EBU",
        ),
        RdsCharset::Utf8 => {
            if let Some((s, _)) = try_decode_utf8_spans(raw, received_mask, limit) {
                (s, "UTF-8")
            } else {
                // Lossy UTF-8 fallback if mid-stream corruption occurred
                let mut clean = Vec::with_capacity(limit);
                for i in 0..limit {
                    let b = if ((received_mask >> i) & 1) != 0 {
                        match raw[i] {
                            0x0A | 0x0B | 0x09 => b' ',
                            x if x < 0x20 => b' ',
                            x => x,
                        }
                    } else {
                        b' '
                    };
                    clean.push(b);
                }
                (String::from_utf8_lossy(&clean).into_owned(), "UTF-8")
            }
        }
        RdsCharset::Windows1250 => (
            decode_single_byte_table(raw, received_mask, limit, &CP1250_UPPER),
            "CP1250",
        ),
        RdsCharset::Iso8859_2 => (
            decode_single_byte_table(raw, received_mask, limit, &ISO8859_2_UPPER),
            "ISO-8859-2",
        ),
        RdsCharset::Windows1252 => (
            decode_single_byte_table(raw, received_mask, limit, &CP1252_UPPER),
            "CP1252",
        ),
        RdsCharset::Auto => {
            if !has_high_byte && !has_ebu_shift {
                return (
                    decode_ebu_with_repertoire(raw, received_mask, repertoire, limit),
                    "ASCII",
                );
            }

            // Explicit EN 50067 G1/G2 shift sequences unambiguously identify EBU Annex E encoding
            if has_ebu_shift {
                return (
                    decode_ebu_with_repertoire(raw, received_mask, repertoire, limit),
                    "EBU",
                );
            }

            // Valid multi-byte UTF-8 (with zero C1 control characters) wins unambiguously
            if let Some((utf8_str, true)) = try_decode_utf8_spans(raw, received_mask, limit) {
                return (utf8_str, "UTF-8");
            }

            // Single-byte extended encoding: evaluate IEC 62106 EBU G0 vs CP1250 / ISO-8859-2 / CP1252
            let ebu = decode_ebu_with_repertoire(raw, received_mask, repertoire, limit);
            let cp1250 = decode_single_byte_table(raw, received_mask, limit, &CP1250_UPPER);
            let latin2 = decode_single_byte_table(raw, received_mask, limit, &ISO8859_2_UPPER);
            let cp1252 = decode_single_byte_table(raw, received_mask, limit, &CP1252_UPPER);

            let candidates: [(&str, String, i32); 4] = [
                ("EBU", ebu, 1),
                ("CP1250", cp1250, if central_eu { 1 } else { -2 }),
                ("ISO-8859-2", latin2, if central_eu { 0 } else { -3 }),
                ("CP1252", cp1252, if central_eu { -2 } else { 1 }),
            ];

            let mut best_tag = "EBU";
            let mut best_str = String::new();
            let mut best_score = i32::MIN;

            for (tag, text, base_bonus) in candidates {
                let station_bonus = if preferred_encoding == Some(tag) { 4 } else { 0 };
                let table_validity =
                    score_raw_byte_table_validity(tag, raw, received_mask, limit);
                let sc = score_decoded_orthography(
                    &text,
                    central_eu,
                    base_bonus + station_bonus + table_validity,
                );
                if sc > best_score {
                    best_score = sc;
                    best_tag = tag;
                    best_str = text;
                }
            }

            (best_str, best_tag)
        }
    }
}

pub fn pty_name_rds(pty: u8) -> &'static str {
    match pty & 0x1F {
        0 => "",
        1 => "News",
        2 => "Current Affairs",
        3 => "Information",
        4 => "Sport",
        5 => "Education",
        6 => "Drama",
        7 => "Culture",
        8 => "Science",
        9 => "Varied",
        10 => "Pop Music",
        11 => "Rock Music",
        12 => "Easy Listening",
        13 => "Light Classical",
        14 => "Serious Classical",
        15 => "Other Music",
        16 => "Weather",
        17 => "Finance",
        18 => "Children",
        19 => "Social Affairs",
        20 => "Religion",
        21 => "Phone In",
        22 => "Travel",
        23 => "Leisure",
        24 => "Jazz Music",
        25 => "Country Music",
        26 => "National Music",
        27 => "Oldies Music",
        28 => "Folk Music",
        29 => "Documentary",
        30 => "Alarm Test",
        31 => "ALARM!",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_rds_block(data16: u16, offset10: u16) -> u32 {
        let check = rds_crc10(data16) ^ offset10;
        ((data16 as u32) << 10) | (check as u32)
    }

    fn push_group_bits(bits: &mut Vec<u8>, a: u16, b: u16, c: u16, d: u16) {
        for (word, off) in [
            (a, OFFSET_A),
            (b, OFFSET_B),
            (c, OFFSET_C),
            (d, OFFSET_D),
        ] {
            let blk = pack_rds_block(word, off);
            for i in (0..26).rev() {
                bits.push(((blk >> i) & 1) as u8);
            }
        }
    }

    #[test]
    fn decodes_live_57khz_bpsk_rds_over_240khz_mpx() {
        let pi: u16 = 0x5201;
        let ps = b"SLOVENSK";
        let rt = b"STVR Radio Slovensko 90.1 MHz\r  ";

        let mut msg_bits: Vec<u8> = Vec::new();
        for _ in 0..5 {
            for seg in 0..4u16 {
                let b = (1 << 10) | (1 << 5) | (1 << 3) | seg;
                let c = ((26u16) << 8) | 160u16;
                let d =
                    ((ps[(seg * 2) as usize] as u16) << 8) | (ps[(seg * 2 + 1) as usize] as u16);
                push_group_bits(&mut msg_bits, pi, b, c, d);
            }
            for seg in 0..8u16 {
                let b = (2 << 12) | (1 << 10) | (1 << 5) | seg;
                let base = (seg * 4) as usize;
                let c = ((rt[base] as u16) << 8) | (rt[base + 1] as u16);
                let d = ((rt[base + 2] as u16) << 8) | (rt[base + 3] as u16);
                push_group_bits(&mut msg_bits, pi, b, c, d);
            }
        }

        let sr = 240_000.0f32;
        let samples_per_bit = sr / RDS_BITRATE_HZ;
        let total_samples = ((msg_bits.len() as f32) * samples_per_bit) as usize;

        let mut dec = RdsDecoder::default();
        dec.configure(sr);

        let mut diff_state = 0u8;
        let mut diff_bits = Vec::with_capacity(msg_bits.len());
        for &b in &msg_bits {
            diff_state ^= b;
            diff_bits.push(diff_state);
        }

        let phase_offset = 1.13f32;
        for n in 0..total_samples {
            let t = (n as f32) / sr;
            let bit_pos = (n as f32) / samples_per_bit;
            let bit_idx = (bit_pos.floor() as usize).min(diff_bits.len() - 1);
            let frac = bit_pos - (bit_idx as f32);
            let d = diff_bits[bit_idx];
            let chip = if d == 1 {
                if frac < 0.5 { 1.0 } else { -1.0 }
            } else if frac < 0.5 {
                -1.0
            } else {
                1.0
            };

            let audio = 0.45 * (TAU * 1_000.0 * t).sin();
            let pilot = 0.09 * (TAU * 19_000.0 * t).cos();
            let rds = 0.045 * chip * (TAU * 57_000.0 * t + phase_offset).cos();
            dec.process_mpx_sample(audio + pilot + rds);
        }

        assert!(dec.snapshot.synced, "expected RDS lock");
        assert_eq!(dec.snapshot.pi, Some(0x5201));
        assert_eq!(dec.snapshot.ps, "SLOVENSK");
        assert_eq!(dec.snapshot.radiotext, "STVR Radio Slovensko 90.1 MHz");
        assert_eq!(dec.snapshot.pty_label, "News");
        assert!(dec.snapshot.tp);
    }

    #[test]
    fn rds_encoding_handles_ebu_g0_g1_utf8_cp1250_and_iso8859_2_diacritics() {
        // 1. Standard IEC 62106 EBU G0 (including fixed 0xCD = 'Ž', 0xDD = 'ž', 0xEA = 'Ŕ', 0xFA = 'ŕ', 0xA5 = 'ě')
        let ebu_bytes = [
            b'R', 0x80, b'd', b'i', b'o', b' ', b'R', b'e', b'g', b'i', b'n', b'a', b' ', b'-',
            b' ', 0xCD, b'i', b'l', b'i', b'n', b'a', b' ', b'(', 0xDB, b'o', b' ', b'h', b'r',
            0x80, b',', b' ', b'v', 0xFA, b'b', b'a', b',', b' ', b'k', b'a', 0xDD, b'd', 0xF5,
            b')',
        ];
        let (decoded_ebu, tag_ebu) =
            decode_rds_bytes_with_charset(&ebu_bytes, RdsCharset::Auto, true);
        assert_eq!(tag_ebu, "EBU");
        assert_eq!(decoded_ebu, "Rádio Regina - Žilina (čo hrá, vŕba, každý)");

        // 2. UTF-8 RadioText (with full Slovak diacritics č, š, ť, ž, ľ, ď, ň, ô, ä, á, é, í, ó, ú, ý)
        let utf8_text = "Práve hrá: Žbirka - Čo bolí, to prebolí (ľudová, šťastie, ďakujeme)";
        let (decoded_utf8, tag_utf8) =
            decode_rds_bytes_with_charset(utf8_text.as_bytes(), RdsCharset::Auto, true);
        assert_eq!(tag_utf8, "UTF-8");
        assert_eq!(decoded_utf8, utf8_text);

        // 3. Partial UTF-8 arrival across 4-byte Group 2A segment boundary (no mojibake flicker!)
        let mut partial_rt = [b' '; 64];
        let src = "Rádio Žilina".as_bytes(); // "R\xc3\xa1dio \xc5\xbdilina" -> 'Ž' starts at byte 7 (0xC5) and ends at byte 8 (0xBD)!
        // Simulate receiving segment 0 (0..4) and segment 1 (4..8, ending with orphan 0xC5!), while segment 2 (8..12) hasn't arrived yet
        partial_rt[0..8].copy_from_slice(&src[0..8]);
        let mask_seg01: u128 = 0xFF;
        let (partial_str, partial_tag) = decode_rds_field(
            &partial_rt,
            mask_seg01,
            &[EbuTable::G0; 64],
            RdsCharset::Auto,
            true,
        );
        assert_eq!(partial_tag, "UTF-8");
        assert_eq!(partial_str.trim_end(), "Rádio");

        // 4. Windows-1250 (CP1250) studio playout feed (`R\xE1dio ... - \x8Eilina`)
        let cp1250_bytes = b"STVR R\xE1dio Slovensko - \x8Eilina (\xBCudov\xE1 \x9A\x9Dastie)";
        let (decoded_1250, tag_1250) =
            decode_rds_bytes_with_charset(cp1250_bytes, RdsCharset::Auto, true);
        assert_eq!(tag_1250, "CP1250");
        assert_eq!(
            decoded_1250,
            "STVR Rádio Slovensko - Žilina (Ľudová šťastie)"
        );

        // 5. ISO-8859-2 (Latin-2) transmitter feed (`R\xE1dio ... - \xAEilina`)
        let latin2_bytes = b"STVR R\xE1dio Regina - \xAEilina";
        let (decoded_l2, tag_l2) =
            decode_rds_bytes_with_charset(latin2_bytes, RdsCharset::Auto, true);
        assert!(matches!(tag_l2, "ISO-8859-2" | "CP1250"));
        assert_eq!(decoded_l2, "STVR Rádio Regina - Žilina");

        // 6. EN 50067 G1 table switching (`0x0E, 0x0E`) for Slovak `ľ` (0xA1), `ť` (0xA8), `ď` (0xD2)
        let mut dec = RdsDecoder::default();
        dec.snapshot.pi = Some(0x5201);
        dec.rt_ab_flag = Some(false);
        dec.apply_rt_pair(0, 0x0E, 0x0E); // Switch pos 0..64 to G1
        dec.apply_rt_pair(0, 0xA1, b'u'); // 'ľ', 'u'
        dec.apply_rt_pair(2, 0xD2, 0xA8); // 'ď', 'ť'
        dec.apply_rt_pair(4, 0x0D, b' '); // Terminator
        dec.refresh_decoded_strings();
        assert_eq!(dec.snapshot.radiotext, "ľuďť");
        assert_eq!(dec.snapshot.detected_encoding, "EBU");
    }

    #[test]
    fn rds_auto_disambiguates_hard_slovak_czech_german_and_ert_diacritics() {
        // Hard CP1250 Slovak/Czech words that previously collided with EBU G0 (`KOÑICE`, `ǧaıkź`, `kaıdź`, `dobrź`, `ŕdolie`, `Úeskź`)
        let hard_cp1250_cases: &[(&[u8], &str)] = &[
            (b"KO\x8AICE", "KOŠICE"),
            (b"Ko\x9Aice", "Košice"),
            (b"\x9Da\x9Ek\xFD", "ťažký"),
            (b"ka\x9Ed\xFD", "každý"),
            (b"dobr\xFD de\xF2", "dobrý deň"),
            (b"\xFAdolie", "údolie"),
            (b"\xC8esk\xFD rozhlas", "Český rozhlas"),
            (b"R\xC1DIO", "RÁDIO"),
        ];
        for &(raw, expected) in hard_cp1250_cases {
            let (decoded, tag) = decode_rds_bytes_with_charset(raw, RdsCharset::Auto, true);
            assert_eq!(
                decoded, expected,
                "failed on CP1250 {expected:?} (got {decoded:?} via {tag})"
            );
        }

        // Authentic EBU G0 Slovak `údolie` (0x88='ú') and syllabic `vŕba` (0xFA='ŕ') still decode as EBU!
        let (ebu_udolie, tag_u) =
            decode_rds_bytes_with_charset(&[0x88, b'd', b'o', b'l', b'i', b'e'], RdsCharset::Auto, true);
        assert_eq!(tag_u, "EBU");
        assert_eq!(ebu_udolie, "údolie");

        let (ebu_vrba, tag_v) =
            decode_rds_bytes_with_charset(&[b'v', 0xFA, b'b', b'a'], RdsCharset::Auto, true);
        assert_eq!(tag_v, "EBU");
        assert_eq!(ebu_vrba, "vŕba");

        // Austrian ORF Ö3 (`PI 0xA203`, no ECC yet, received near Bratislava border where geo_central_eu = true)
        let mut orf = RdsDecoder::default();
        orf.set_geo_central_eu(true);
        orf.snapshot.pi = Some(0xA203);
        orf.ps_raw = *b"HITR \xD63 ";
        orf.ps_received_mask = 0xFF;
        orf.refresh_decoded_strings();
        assert_eq!(orf.snapshot.ps, "HITR Ö3 ");

        // ODA eRT (0x6552) in Group 3A: bit 0 == 1 means UTF-8, bit 0 == 0 means UCS-2 BE
        let mut ert_utf8 = RdsDecoder::default();
        let pi = 0x5201u16;
        // Group 3A mapping Group 6A (0b0110_0 = 12) to AID 0x6552 with w[2] bit 0 = 1 (UTF-8)
        ert_utf8.decode_complete_group([pi, (3 << 12) | 12, 0x0001, 0x6552]);
        let msg = "Rádio Slovensko — ľščťžýáíé\r";
        let mut padded = [b' '; 64];
        padded[..msg.len()].copy_from_slice(msg.as_bytes());
        for seg in 0..12usize {
            let b = (6 << 12) | (seg as u16);
            let c = ((padded[seg * 4] as u16) << 8) | (padded[seg * 4 + 1] as u16);
            let d = ((padded[seg * 4 + 2] as u16) << 8) | (padded[seg * 4 + 3] as u16);
            ert_utf8.decode_complete_group([pi, b, c, d]);
        }
        assert_eq!(ert_utf8.snapshot.radiotext, "Rádio Slovensko — ľščťžýáíé");
        assert_eq!(ert_utf8.snapshot.detected_encoding, "UTF-8");

        // ODA eRT (0x6552) with bit 0 == 0 (true UCS-2 BE)
        let mut ert_ucs2 = RdsDecoder::default();
        ert_ucs2.decode_complete_group([pi, (3 << 12) | 12, 0x0000, 0x6552]);
        let ucs2_chars: Vec<u16> = "Žilina ČRo\r".encode_utf16().collect();
        let mut ucs2_bytes = [0u8; 24];
        for (i, &u) in ucs2_chars.iter().enumerate() {
            let be = u.to_be_bytes();
            ucs2_bytes[i * 2] = be[0];
            ucs2_bytes[i * 2 + 1] = be[1];
        }
        for seg in 0..6usize {
            let b = (6 << 12) | (seg as u16);
            let c = ((ucs2_bytes[seg * 4] as u16) << 8) | (ucs2_bytes[seg * 4 + 1] as u16);
            let d = ((ucs2_bytes[seg * 4 + 2] as u16) << 8) | (ucs2_bytes[seg * 4 + 3] as u16);
            ert_ucs2.decode_complete_group([pi, b, c, d]);
        }
        assert_eq!(ert_ucs2.snapshot.radiotext, "Žilina ČRo");
        assert_eq!(ert_ucs2.snapshot.detected_encoding, "UCS-2");

        // RDS2 Group 15A UTF-8 Long PS (`display_ps()` returns full diacritic station name)
        let mut lps_dec = RdsDecoder::default();
        let lps_msg = "Rádio Regina Stred\r         ";
        let lps_b = lps_msg.as_bytes();
        for seg in 0..7usize {
            let b = (15 << 12) | (seg as u16);
            let c = ((lps_b[seg * 4] as u16) << 8) | (lps_b[seg * 4 + 1] as u16);
            let d = ((lps_b[seg * 4 + 2] as u16) << 8) | (lps_b[seg * 4 + 3] as u16);
            lps_dec.decode_complete_group([pi, b, c, d]);
        }
        assert_eq!(lps_dec.snapshot.display_ps(), "Rádio Regina Stred");
    }
}
