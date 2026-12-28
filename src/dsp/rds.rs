//! IEC 62106 / EN 50067 FM Broadcast RDS (Radio Data System) 57 kHz BPSK decoder.
//!
//! Pipeline:
//!   1. Complex 57 kHz Costas NCO downconverter on WFM multiplex (`mpx`) signal
//!   2. Cascaded 2.4 kHz 2nd-order Butterworth I/Q low-pass filters + decimation to ~23.75 kHz
//!   3. Decision-directed BPSK Costas carrier recovery loop
//!   4. Half-bit (`1 / 2375 s`) biphase (Manchester) matched filter + Gardner timing recovery (`1187.5 bps`)
//!      with automatic half-symbol slip recovery
//!   5. Differential decoding (180° carrier-phase invariant)
//!   6. 26-bit block synchronization & CRC-10 (`g(x) = x^10 + x^8 + x^7 + x^5 + x^4 + x^3 + 1`)
//!      with Offset Words `A`, `B`, `C`, `C'`, `D` and single/burst error correction
//!   7. Group 0A/0B (`PS` 8-char name, `TP`, `TA`, `MS`, `DI`, `AF`), Group 2A/2B (`RadioText` 64-char),
//!      and `PI` / `PTY` extraction.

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
    pub radiotext: String,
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
        self.pi.is_some() || !self.ps.trim().is_empty() || !self.radiotext.trim().is_empty()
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

/// Precomputed single-bit & up-to-4-bit burst error correction table (`syndrome10 -> 26-bit error mask`).
struct BurstCorrector {
    table: [u32; 1024],
}

impl Default for BurstCorrector {
    fn default() -> Self {
        let mut table = [0u32; 1024];
        // Populate higher-weight bursts first, then overwrite with single-bit errors so minimal weight wins
        for burst_pattern in (1u32..16).rev() {
            if (burst_pattern & 1) == 0 {
                continue;
            }
            let width = 32 - burst_pattern.leading_zeros();
            for shift in 0..=(26 - width) {
                let err26 = burst_pattern << shift;
                let syn = syndrome_of_26bit(err26) as usize;
                if syn != 0 {
                    table[syn] = err26;
                }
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

    // Decoded station state (with stability confirmation for PS & PI)
    pi_candidate: u16,
    pi_confirm: u8,
    ps_chars: [u8; 8],
    ps_staging: [u8; 8],
    ps_seg_mask: u8,
    rt_chars: [u8; 64],
    rt_ab_flag: Option<bool>,
    af_codes: Vec<u8>,
    pub snapshot: RdsSnapshot,
}

#[allow(clippy::default_constructed_unit_structs)]
impl Default for RdsDecoder {
    fn default() -> Self {
        let mut dec = Self {
            configured_sr: 0.0,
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
            ps_chars: [b' '; 8],
            ps_staging: [b' '; 8],
            ps_seg_mask: 0,
            rt_chars: [b' '; 64],
            rt_ab_flag: None,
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
        self.ps_chars = [b' '; 8];
        self.ps_staging = [b' '; 8];
        self.ps_seg_mask = 0;
        self.rt_chars = [b' '; 64];
        self.rt_ab_flag = None;
        self.af_codes.clear();
        self.snapshot = RdsSnapshot::default();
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

        // Convert baseband loop corrections back to IF sample-rate radians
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
            let gardner_err =
                ((self.mid_hold / sym_mag) * (s_prev - s_cur)).clamp(-1.0, 1.0);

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
            if corr != 0 && corr.count_ones() <= 2 {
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
            }
        } else {
            self.pi_candidate = pi;
            self.pi_confirm = 1;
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

        self.snapshot.tp = tp;
        self.snapshot.pty = pty;
        self.snapshot.pty_label = pty_name_rds(pty);

        match (group_type, version_b) {
            // Group 0A / 0B: Basic tuning & 8-char Program Service (PS) name
            (0, is_0b) => {
                let ta = ((b >> 4) & 1) != 0;
                let ms = ((b >> 3) & 1) != 0;
                let di_bit = ((b >> 2) & 1) != 0;
                let seg = (b & 0x03) as usize;

                self.snapshot.ta = ta;
                self.snapshot.music = ms;
                // In Group 0, DI segment 3 (addr 0 => d3, addr 3 => d0 stereo flag!)
                if seg == 3 {
                    self.snapshot.stereo_flag = di_bit;
                }

                if !is_0b {
                    self.extract_af_pair((w[2] >> 8) as u8, (w[2] & 0xFF) as u8);
                }

                let c0 = sanitize_rds_byte((w[3] >> 8) as u8);
                let c1 = sanitize_rds_byte((w[3] & 0xFF) as u8);
                let pos = seg * 2;
                self.ps_staging[pos] = c0;
                self.ps_staging[pos + 1] = c1;
                self.ps_seg_mask |= 1 << seg;

                if self.ps_seg_mask == 0x0F {
                    self.ps_chars = self.ps_staging;
                    self.ps_seg_mask = 0;
                    self.snapshot.ps = decode_rds_bytes(&self.ps_chars);
                } else if self.snapshot.ps.trim().len() < 8 {
                    self.ps_chars[pos] = c0;
                    self.ps_chars[pos + 1] = c1;
                    self.snapshot.ps = decode_rds_bytes(&self.ps_chars);
                }
            }
            // Group 2A: 64-character RadioText (4 chars per group across C & D)
            (2, false) => {
                let ab = ((b >> 4) & 1) != 0;
                if self.rt_ab_flag != Some(ab) {
                    self.rt_chars = [b' '; 64];
                    self.rt_ab_flag = Some(ab);
                }
                let seg = (b & 0x0F) as usize;
                let pos = seg * 4;
                let raw = [
                    (w[2] >> 8) as u8,
                    (w[2] & 0xFF) as u8,
                    (w[3] >> 8) as u8,
                    (w[3] & 0xFF) as u8,
                ];
                self.apply_rt_bytes(pos, &raw);
            }
            // Group 2B: 32-character RadioText (2 chars per group in D)
            (2, true) => {
                let ab = ((b >> 4) & 1) != 0;
                if self.rt_ab_flag != Some(ab) {
                    self.rt_chars = [b' '; 64];
                    self.rt_ab_flag = Some(ab);
                }
                let seg = (b & 0x0F) as usize;
                let pos = seg * 2;
                let raw = [(w[3] >> 8) as u8, (w[3] & 0xFF) as u8];
                self.apply_rt_bytes(pos, &raw);
            }
            _ => {}
        }
    }

    fn apply_rt_bytes(&mut self, start_pos: usize, bytes: &[u8]) {
        for (i, &b) in bytes.iter().enumerate() {
            let idx = start_pos + i;
            if idx >= 64 {
                break;
            }
            if b == 0x0D {
                // 0x0D carriage return marks end of RadioText message in IEC 62106
                for rem in idx..64 {
                    self.rt_chars[rem] = b' ';
                }
                break;
            }
            self.rt_chars[idx] = sanitize_rds_byte(b);
        }
        self.snapshot.radiotext = decode_rds_bytes(&self.rt_chars).trim_end().to_string();
    }

    fn extract_af_pair(&mut self, b0: u8, b1: u8) {
        for code in [b0, b1] {
            if (1..=204).contains(&code) && !self.af_codes.contains(&code) && self.af_codes.len() < 12 {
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

fn sanitize_rds_byte(b: u8) -> u8 {
    if b < 0x20 {
        b' '
    } else {
        b
    }
}

/// Maps IEC 62106 Annex E default G0 Latin/Central-European RDS character table to UTF-8.
fn decode_rds_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let ch = match b {
            0x20..=0x7E => b as char,
            0x80 => 'á',
            0x81 => 'à',
            0x82 => 'é',
            0x83 => 'è',
            0x84 => 'í',
            0x85 => 'ì',
            0x86 => 'ó',
            0x87 => 'ò',
            0x88 => 'ú',
            0x89 => 'ù',
            0x8A => 'Ñ',
            0x8B => 'Ç',
            0x8C => 'Ş',
            0x8D => 'β',
            0x8E => '¡',
            0x8F => 'Ĳ',
            0x90 => 'â',
            0x91 => 'ä',
            0x92 => 'ê',
            0x93 => 'ë',
            0x94 => 'î',
            0x95 => 'ï',
            0x96 => 'ô',
            0x97 => 'ö',
            0x98 => 'û',
            0x99 => 'ü',
            0x9A => 'ñ',
            0x9B => 'ç',
            0x9C => 'ş',
            0x9D => 'ğ',
            0x9E => 'ı',
            0x9F => 'ĳ',
            0xA6 => 'ň',
            0xA7 => 'ő',
            0xA9 => '€',
            0xAC => 'Š',
            0xAE => 'Ž',
            0xB6 => 'ń',
            0xB7 => 'ű',
            0xBC => 'š',
            0xBE => 'ž',
            0xC0 => 'Á',
            0xC2 => 'É',
            0xC4 => 'Í',
            0xC6 => 'Ó',
            0xC8 => 'Ú',
            0xCA => 'Ř',
            0xCB => 'Č',
            0xCC => 'Š',
            0xCE => 'Ž',
            0xD1 => 'Ä',
            0xD6 => 'Ô',
            0xD7 => 'Ö',
            0xD9 => 'Ü',
            0xDA => 'ř',
            0xDB => 'č',
            0xDC => 'š',
            0xDE => 'ž',
            0xE1 => 'Å',
            0xE2 => 'Æ',
            0xE5 => 'Ý',
            0xEC => 'Ć',
            0xEE => 'Ź',
            0xF5 => 'ý',
            0xFB => 'ć',
            0xFE => 'ź',
            _ => ' ',
        };
        out.push(ch);
    }
    out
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
        // Build authentic IEC 62106 Group 0A (PS = "SLOVENSK", PI = 0x5201, PTY = 1 News, TP = 1)
        // and Group 2A (RT = "STVR Radio Slovensko 90.1 MHz")
        let pi: u16 = 0x5201;
        let ps = b"SLOVENSK";
        let rt = b"STVR Radio Slovensko 90.1 MHz\r  ";

        let mut msg_bits: Vec<u8> = Vec::new();
        // Repeat frames a few times just like a real FM broadcast carousel
        for _ in 0..5 {
            for seg in 0..4u16 {
                // Group 0A: type=0, ver=0, TP=1 (bit 10), PTY=1 (bits 9..5), TA=0, MS=1 (bit 3)
                let b = (1 << 10) | (1 << 5) | (1 << 3) | seg;
                let c = ((26u16) << 8) | 160u16; // AF: 90.1 MHz (26), 103.5 MHz (160)
                let d = ((ps[(seg * 2) as usize] as u16) << 8) | (ps[(seg * 2 + 1) as usize] as u16);
                push_group_bits(&mut msg_bits, pi, b, c, d);
            }
            for seg in 0..8u16 {
                // Group 2A: type=2 (0x2000), ver=0, TP=1, PTY=1, AB=0, seg=0..8
                let b = (2 << 12) | (1 << 10) | (1 << 5) | seg;
                let base = (seg * 4) as usize;
                let c = ((rt[base] as u16) << 8) | (rt[base + 1] as u16);
                let d = ((rt[base + 2] as u16) << 8) | (rt[base + 3] as u16);
                push_group_bits(&mut msg_bits, pi, b, c, d);
            }
        }

        // Differential encoding + Manchester biphase modulation onto 57 kHz carrier at 240 kHz MPX
        // combined with a 1 kHz audio tone + 19 kHz stereo pilot!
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

        let phase_offset = 1.13f32; // arbitrary non-zero carrier phase offset!
        for n in 0..total_samples {
            let t = (n as f32) / sr;
            let bit_pos = (n as f32) / samples_per_bit;
            let bit_idx = (bit_pos.floor() as usize).min(diff_bits.len() - 1);
            let frac = bit_pos - (bit_idx as f32);
            let d = diff_bits[bit_idx];
            // Manchester biphase: +1 in first half, -1 in second half for 1; inverted for 0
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
}
