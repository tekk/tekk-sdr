//! Pure-Rust **PSK** (`BPSK31`, `BPSK63`, `BPSK125`, `BPSK250`, `QPSK31`, `QPSK63`, `QPSK125`)
//! demodulator, multi-carrier passband skimmer, and ITU-R M.2034 / G3PLX Varicode codec.

use std::f32::consts::{PI, TAU};

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

/// Official 128-entry ITU-R M.2034 / Peter Martinez (G3PLX) PSK31 Varicode table (`ASCII 0..=127`).
/// Every codeword begins and ends with `'1'` and contains no `"00"` substring; `"00"` delimits characters.
pub const VARICODE_TABLE: [&str; 128] = [
    "1010101011", //   0 NUL
    "1011011011", //   1 SOH
    "1011101101", //   2 STX
    "1101110111", //   3 ETX
    "1011101011", //   4 EOT
    "1101011111", //   5 ENQ
    "1011101111", //   6 ACK
    "1011111101", //   7 BEL
    "1011111111", //   8 BS
    "11101111",   //   9 HT
    "11101",      //  10 LF
    "1101101111", //  11 VT
    "1011011101", //  12 FF
    "11111",      //  13 CR
    "1101110101", //  14 SO
    "1110101011", //  15 SI
    "1011110111", //  16 DLE
    "1011110101", //  17 DC1
    "1110101101", //  18 DC2
    "1110101111", //  19 DC3
    "1101011011", //  20 DC4
    "1101101011", //  21 NAK
    "1101101101", //  22 SYN
    "1101010111", //  23 ETB
    "1101111011", //  24 CAN
    "1101111101", //  25 EM
    "1110110111", //  26 SUB
    "1101010101", //  27 ESC
    "1101011101", //  28 FS
    "1110111011", //  29 GS
    "1011111011", //  30 RS
    "1101111111", //  31 US
    "1",          //  32 ' '
    "111111111",  //  33 '!'
    "101011111",  //  34 '"'
    "111110101",  //  35 '#'
    "111011011",  //  36 '$'
    "1011010101", //  37 '%'
    "1010111011", //  38 '&'
    "101111111",  //  39 '\''
    "11111011",   //  40 '('
    "11110111",   //  41 ')'
    "101101111",  //  42 '*'
    "111011111",  //  43 '+'
    "1110101",    //  44 ','
    "110101",     //  45 '-'
    "1010111",    //  46 '.'
    "110101111",  //  47 '/'
    "10110111",   //  48 '0'
    "10111101",   //  49 '1'
    "11101101",   //  50 '2'
    "11111111",   //  51 '3'
    "101110111",  //  52 '4'
    "101011011",  //  53 '5'
    "101101011",  //  54 '6'
    "110101101",  //  55 '7'
    "110101011",  //  56 '8'
    "110110111",  //  57 '9'
    "11110101",   //  58 ':'
    "110111101",  //  59 ';'
    "111101101",  //  60 '<'
    "1010101",    //  61 '='
    "111010111",  //  62 '>'
    "1010101111", //  63 '?'
    "1010111101", //  64 '@'
    "1111101",    //  65 'A'
    "11101011",   //  66 'B'
    "10101101",   //  67 'C'
    "10110101",   //  68 'D'
    "1110111",    //  69 'E'
    "11011011",   //  70 'F'
    "11111101",   //  71 'G'
    "101010101",  //  72 'H'
    "1111111",    //  73 'I'
    "111111101",  //  74 'J'
    "101111101",  //  75 'K'
    "11010111",   //  76 'L'
    "10111011",   //  77 'M'
    "11011101",   //  78 'N'
    "10101011",   //  79 'O'
    "11010101",   //  80 'P'
    "111011101",  //  81 'Q'
    "10101111",   //  82 'R'
    "1101111",    //  83 'S'
    "1101101",    //  84 'T'
    "101010111",  //  85 'U'
    "110110101",  //  86 'V'
    "101011101",  //  87 'W'
    "101110101",  //  88 'X'
    "101111011",  //  89 'Y'
    "1010101101", //  90 'Z'
    "111110111",  //  91 '['
    "111101111",  //  92 '\\'
    "111111011",  //  93 ']'
    "1010111111", //  94 '^'
    "101101101",  //  95 '_'
    "1011011111", //  96 '`'
    "1011",       //  97 'a'
    "1011111",    //  98 'b'
    "101111",     //  99 'c'
    "101101",     // 100 'd'
    "11",         // 101 'e'
    "111101",     // 102 'f'
    "1011011",    // 103 'g'
    "101011",     // 104 'h'
    "1101",       // 105 'i'
    "111101011",  // 106 'j'
    "10111111",   // 107 'k'
    "11011",      // 108 'l'
    "111011",     // 109 'm'
    "1111",       // 110 'n'
    "111",        // 111 'o'
    "111111",     // 112 'p'
    "110111111",  // 113 'q'
    "10101",      // 114 'r'
    "10111",      // 115 's'
    "101",        // 116 't'
    "110111",     // 117 'u'
    "1111011",    // 118 'v'
    "1101011",    // 119 'w'
    "11011111",   // 120 'x'
    "1011101",    // 121 'y'
    "111010101",  // 122 'z'
    "1010110111", // 123 '{'
    "110111011",  // 124 '|'
    "1010110101", // 125 '}'
    "1011010111", // 126 '~'
    "1110110101", // 127 DEL
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PskSubMode {
    #[default]
    Bpsk31,
    Bpsk63,
    Bpsk125,
    Bpsk250,
    Qpsk31,
    Qpsk63,
    Qpsk125,
}

impl PskSubMode {
    pub const ALL: [PskSubMode; 7] = [
        Self::Bpsk31,
        Self::Bpsk63,
        Self::Bpsk125,
        Self::Bpsk250,
        Self::Qpsk31,
        Self::Qpsk63,
        Self::Qpsk125,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bpsk31 => "BPSK31 (31.25 Bd)",
            Self::Bpsk63 => "BPSK63 (62.5 Bd)",
            Self::Bpsk125 => "BPSK125 (125 Bd)",
            Self::Bpsk250 => "BPSK250 (250 Bd)",
            Self::Qpsk31 => "QPSK31 (FEC 31.25 Bd)",
            Self::Qpsk63 => "QPSK63 (FEC 62.5 Bd)",
            Self::Qpsk125 => "QPSK125 (FEC 125 Bd)",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Bpsk31 => "PSK31",
            Self::Bpsk63 => "PSK63",
            Self::Bpsk125 => "PSK125",
            Self::Bpsk250 => "PSK250",
            Self::Qpsk31 => "QPSK31",
            Self::Qpsk63 => "QPSK63",
            Self::Qpsk125 => "QPSK125",
        }
    }

    pub fn baud_rate(self) -> f32 {
        match self {
            Self::Bpsk31 | Self::Qpsk31 => 31.25,
            Self::Bpsk63 | Self::Qpsk63 => 62.5,
            Self::Bpsk125 | Self::Qpsk125 => 125.0,
            Self::Bpsk250 => 250.0,
        }
    }

    pub fn is_qpsk(self) -> bool {
        matches!(self, Self::Qpsk31 | Self::Qpsk63 | Self::Qpsk125)
    }
}

/// Decodes a single right-justified Varicode integer (with trailing `"00"` already stripped)
/// into its corresponding ASCII byte `0..=127`.
pub fn varicode_decode_pattern(pat: u16) -> Option<u8> {
    if pat == 0 || pat > 0x07FF {
        return None;
    }
    for (ascii, code_str) in VARICODE_TABLE.iter().enumerate() {
        let mut v = 0u16;
        for b in code_str.bytes() {
            v = (v << 1) | u16::from(b == b'1');
        }
        if v == pat {
            return Some(ascii as u8);
        }
    }
    None
}

/// Encodes an ASCII text string into a stream of G3PLX Varicode bits (`1`/`0`),
/// surrounded by idle `'0'` phase-reversal preambles and postambles.
pub fn varicode_encode_str(text: &str, preamble_zeros: usize, postamble_ones: usize) -> Vec<u8> {
    let mut bits = Vec::with_capacity(preamble_zeros + text.len() * 10 + postamble_ones);
    bits.extend(std::iter::repeat_n(0u8, preamble_zeros));
    for ch in text.bytes() {
        let idx = (ch & 0x7F) as usize;
        for b in VARICODE_TABLE[idx].bytes() {
            bits.push(u8::from(b == b'1'));
        }
        // Mandatory two-zero character separator
        bits.push(0);
        bits.push(0);
    }
    // Trailing unmodulated carrier tail so last character flushes through Viterbi / Costas cleanly
    bits.extend(std::iter::repeat_n(1u8, postamble_ones));
    bits
}

/// Rate-1/2 `K=5` convolutional encoder (`G1 = 0x19 = 11001`, `G2 = 0x17 = 10111`) for QPSK31/63/125.
pub fn qpsk_conv_encode(bits: &[u8]) -> Vec<(u8, u8)> {
    let mut reg5 = 0usize;
    let mut out = Vec::with_capacity(bits.len());
    for &b in bits {
        reg5 = ((reg5 << 1) | ((b & 1) as usize)) & 0x1F;
        let g1 = ((reg5 & 0x19).count_ones() & 1) as u8;
        let g2 = ((reg5 & 0x17).count_ones() & 1) as u8;
        out.push((g1, g2));
    }
    out
}

/// Sliding-window 16-state `K=5` Viterbi decoder (`depth = 20`) for real-time QPSK streaming.
#[derive(Debug, Clone)]
pub struct StreamingQpskViterbi {
    metrics: [u32; 16],
    history: [u32; 16],
    filled: usize,
}

impl Default for StreamingQpskViterbi {
    fn default() -> Self {
        let mut metrics = [1_000_000; 16];
        metrics[0] = 0;
        Self {
            metrics,
            history: [0; 16],
            filled: 0,
        }
    }
}

impl StreamingQpskViterbi {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn push_dibit(&mut self, rx0: u8, rx1: u8) -> Option<u8> {
        let mut next_m = [1_000_000u32; 16];
        let mut next_h = [0u32; 16];

        for ps in 0..16usize {
            let pm = self.metrics[ps];
            if pm >= 500_000 {
                continue;
            }
            for bit in 0..=1usize {
                let reg5 = (ps << 1) | bit;
                let ns = reg5 & 0x0F;
                let e0 = ((reg5 & 0x19).count_ones() & 1) as u8;
                let e1 = ((reg5 & 0x17).count_ones() & 1) as u8;
                let dist = ((e0 ^ (rx0 & 1)) + (e1 ^ (rx1 & 1))) as u32;
                let cand = pm + dist;
                if cand < next_m[ns] {
                    next_m[ns] = cand;
                    next_h[ns] = (self.history[ps] << 1) | (bit as u32);
                }
            }
        }

        // Normalize metrics to prevent overflow during long QSOs
        let min_m = next_m.iter().copied().min().unwrap_or(0);
        for m in &mut next_m {
            *m = m.saturating_sub(min_m);
        }
        self.metrics = next_m;
        self.history = next_h;
        self.filled += 1;

        const DEPTH: usize = 20;
        if self.filled >= DEPTH {
            let best_st = (0..16)
                .min_by_key(|&s| self.metrics[s])
                .unwrap_or(0);
            Some(((self.history[best_st] >> (DEPTH - 1)) & 1) as u8)
        } else {
            None
        }
    }
}

/// Single-channel BPSK/QPSK demodulator running at `12 000 Hz` internal audio rate.
#[derive(Debug, Clone)]
pub struct PskChannelDemod {
    pub submode: PskSubMode,
    pub nominal_af_hz: f32,
    pub tracked_af_hz: f32,
    pub snr_db: f32,
    pub synced: bool,
    pub live_text: String,
    pub line_buffer: String,

    nco_phase: f32,
    lp_a: Complex32,
    lp_b: Complex32,

    // Gardiner 2-samples/symbol timing recovery (`0.0 .. sps`)
    sym_clock: f32,
    half_captured: bool,
    mid_sample: Complex32,
    prev_sym: Complex32,
    prev_raw_sym: Complex32,

    // Varicode bit accumulator & QPSK Viterbi
    bit_acc: u32,
    bit_len: u8,
    viterbi: StreamingQpskViterbi,
    sig_env: f32,
    err_env: f32,
    chars_since_line_emit: usize,
    idle_symbols: usize,
}

impl PskChannelDemod {
    pub fn new(submode: PskSubMode, af_hz: f32) -> Self {
        Self {
            submode,
            nominal_af_hz: af_hz,
            tracked_af_hz: af_hz,
            snr_db: 0.0,
            synced: false,
            live_text: String::with_capacity(512),
            line_buffer: String::with_capacity(128),
            nco_phase: 0.0,
            lp_a: Complex32::new(0.0, 0.0),
            lp_b: Complex32::new(0.0, 0.0),
            sym_clock: 0.0,
            half_captured: false,
            mid_sample: Complex32::new(0.0, 0.0),
            prev_sym: Complex32::new(1.0, 0.0),
            prev_raw_sym: Complex32::new(1.0, 0.0),
            bit_acc: 0,
            bit_len: 0,
            viterbi: StreamingQpskViterbi::default(),
            sig_env: 1e-4,
            err_env: 1e-4,
            chars_since_line_emit: 0,
            idle_symbols: 0,
        }
    }

    pub fn set_mode_and_freq(&mut self, submode: PskSubMode, af_hz: f32) {
        if self.submode != submode || (self.nominal_af_hz - af_hz).abs() > 2.0 {
            self.submode = submode;
            self.nominal_af_hz = af_hz;
            self.tracked_af_hz = af_hz;
            self.bit_acc = 0;
            self.bit_len = 0;
            self.viterbi.reset();
            self.synced = false;
        }
    }

    pub fn reset(&mut self) {
        let m = self.submode;
        let f = self.nominal_af_hz;
        *self = Self::new(m, f);
    }

    /// Processes a chunk of `12 000 Hz` real SSB audio samples, returning any newly completed
    /// conversational lines (flushed on newline or after 64 chars / end-of-over).
    pub fn process_12k(&mut self, samples: &[f32]) -> Vec<String> {
        const SR: f32 = 12_000.0;
        let baud = self.submode.baud_rate();
        let sps = SR / baud; // 384.0 for PSK31, 192.0 for PSK63, 96.0 for PSK125, 48.0 for PSK250
        // Matched 2-pole exponential low-pass filter (`fc ≈ 0.85 * baud`)
        let alpha = (TAU * 0.85 * baud / SR).clamp(0.004, 0.25);
        let mut completed_lines = Vec::new();

        for &s in samples {
            // Mix tracked AF carrier down to complex baseband
            let (sin_p, cos_p) = self.nco_phase.sin_cos();
            let mixed = Complex32::new(s * cos_p, -s * sin_p) * 2.0;
            self.nco_phase += TAU * self.tracked_af_hz / SR;
            if self.nco_phase >= TAU {
                self.nco_phase -= TAU;
            }

            self.lp_a += (mixed - self.lp_a) * alpha;
            self.lp_b += (self.lp_a - self.lp_b) * alpha;
            let bb = self.lp_b;

            self.sym_clock += 1.0;
            if !self.half_captured && self.sym_clock >= 0.5 * sps {
                self.mid_sample = bb;
                self.half_captured = true;
            }

            if self.sym_clock >= sps {
                self.sym_clock -= sps;
                self.half_captured = false;

                // Gardiner timing error detector: Re{ (cur - prev)^* * mid }
                // Note: `sym_clock` counts UP to `sps`: when `gardiner > 0`, sampling was LATE
                // (transition occurred earlier than `0.5 * sps`), so ADDING advances the next clock!
                let mag = bb.norm().max(1e-6);
                let norm_cur = bb / mag;
                let gardiner = ((norm_cur - self.prev_raw_sym).conj() * (self.mid_sample / mag)).re;
                self.sym_clock = (self.sym_clock + 0.08 * sps * gardiner.clamp(-1.0, 1.0))
                    .clamp(-0.35 * sps, 0.35 * sps);
                self.prev_raw_sym = norm_cur;

                // Differential phase product `diff = cur * conj(prev)`
                let diff = bb * self.prev_sym.conj();
                let diff_mag = diff.norm().max(1e-9);
                let diff_unit = diff / diff_mag;
                self.prev_sym = norm_cur;

                // Costas frequency error (2nd/4th-power decision-directed phase residual)
                let phase_err = if self.submode.is_qpsk() {
                    // Nearest QPSK axis (0, pi/2, pi, -pi/2)
                    let ang = diff_unit.im.atan2(diff_unit.re);
                    let snapped = (ang / (0.5 * PI)).round() * (0.5 * PI);
                    (ang - snapped).clamp(-0.6, 0.6)
                } else {
                    // BPSK: 0 or pi -> sin(2*theta)/2 = re * im
                    (diff_unit.re * diff_unit.im).clamp(-0.5, 0.5)
                };

                self.tracked_af_hz = (self.tracked_af_hz + 0.055 * baud * phase_err)
                    .clamp(self.nominal_af_hz - 20.0, self.nominal_af_hz + 20.0);

                // Coherence / SNR estimator
                self.sig_env = 0.92 * self.sig_env + 0.08 * mag;
                let resid = phase_err.abs() * mag;
                self.err_env = 0.92 * self.err_env + 0.08 * resid.max(1e-6);
                let est_snr = 20.0 * (self.sig_env / self.err_env.max(1e-6)).log10() - 6.0;
                self.snr_db = est_snr.clamp(-15.0, 35.0);
                self.synced = self.snr_db > 3.5;

                // Extract data bit(s)
                if self.submode.is_qpsk() {
                    let ang = diff_unit.im.atan2(diff_unit.re);
                    // Map differential phase: 0° -> (1,1), +90° -> (0,1), 180° -> (0,0), -90° -> (1,0)
                    let (d0, d1) = if ang.abs() <= 0.25 * PI {
                        (1, 1)
                    } else if ang > 0.25 * PI && ang <= 0.75 * PI {
                        (0, 1)
                    } else if ang < -0.25 * PI && ang >= -0.75 * PI {
                        (1, 0)
                    } else {
                        (0, 0)
                    };
                    if let Some(bit) = self.viterbi.push_dibit(d0, d1) {
                        self.push_varicode_bit(bit, &mut completed_lines);
                    }
                } else {
                    // BPSK: no reversal (re >= 0) = '1', 180° phase reversal (re < 0) = '0'
                    let bit = u8::from(diff_unit.re >= 0.0);
                    self.push_varicode_bit(bit, &mut completed_lines);
                }
            }
        }

        completed_lines
    }

    fn push_varicode_bit(&mut self, bit: u8, completed_lines: &mut Vec<String>) {
        if bit == 1 {
            self.idle_symbols = self.idle_symbols.saturating_add(1);
        } else {
            self.idle_symbols = 0;
        }

        self.bit_acc = ((self.bit_acc << 1) | ((bit & 1) as u32)) & 0xFFFF;
        self.bit_len = self.bit_len.saturating_add(1);

        // Two consecutive zeros mark the end of a Varicode character
        if (self.bit_acc & 0b11) == 0 {
            let pat = (self.bit_acc >> 2) as u16;
            self.bit_acc = 0;
            self.bit_len = 0;
            if pat != 0 {
                if let Some(ascii) = varicode_decode_pattern(pat) {
                    self.append_decoded_byte(ascii, completed_lines);
                }
            }
        } else if self.bit_len > 14 {
            // Unmodulated carrier ('111111...') or noise burst -> flush any pending line after idle gap
            if self.idle_symbols >= 24 && !self.line_buffer.trim().is_empty() {
                completed_lines.push(self.line_buffer.trim().to_string());
                self.line_buffer.clear();
                self.chars_since_line_emit = 0;
            }
            self.bit_acc = 0;
            self.bit_len = 0;
        }
    }

    fn append_decoded_byte(&mut self, ascii: u8, completed_lines: &mut Vec<String>) {
        match ascii {
            0x08 => {
                // Backspace
                self.live_text.pop();
                self.line_buffer.pop();
            }
            b'\r' | b'\n' => {
                if !self.live_text.ends_with('\n') {
                    self.live_text.push('\n');
                }
                let trimmed = self.line_buffer.trim();
                if !trimmed.is_empty() {
                    completed_lines.push(trimmed.to_string());
                }
                self.line_buffer.clear();
                self.chars_since_line_emit = 0;
            }
            0x20..=0x7E => {
                let ch = ascii as char;
                self.live_text.push(ch);
                if self.live_text.len() > 1200 {
                    let drain_to = self.live_text.len() - 900;
                    let safe = self
                        .live_text
                        .char_indices()
                        .map(|(i, _)| i)
                        .find(|&i| i >= drain_to)
                        .unwrap_or(0);
                    self.live_text.drain(..safe);
                }
                self.line_buffer.push(ch);
                self.chars_since_line_emit += 1;
                if self.chars_since_line_emit >= 56 && ch == ' ' {
                    let trimmed = self.line_buffer.trim();
                    if !trimmed.is_empty() {
                        completed_lines.push(trimmed.to_string());
                    }
                    self.line_buffer.clear();
                    self.chars_since_line_emit = 0;
                }
            }
            _ => {}
        }
    }
}

/// Synthesizes a genuine cosine-shaped **BPSK / QPSK** audio signal at `12 000 Hz` sample rate.
pub fn modulate_psk_test_12k(submode: PskSubMode, af_hz: f32, text: &str) -> Vec<f32> {
    const SR: f32 = 12_000.0;
    let sps = (SR / submode.baud_rate()).round() as usize;
    let bits = varicode_encode_str(text, 36, 40);

    let mut symbols = Vec::with_capacity(bits.len() + 8);
    let mut cur_phase = Complex32::new(1.0, 0.0);
    symbols.push(cur_phase);

    if submode.is_qpsk() {
        let pairs = qpsk_conv_encode(&bits);
        for (g1, g2) in pairs {
            let rot = match (g1, g2) {
                (1, 1) => Complex32::new(1.0, 0.0),
                (0, 1) => Complex32::new(0.0, 1.0),
                (1, 0) => Complex32::new(0.0, -1.0),
                _ => Complex32::new(-1.0, 0.0),
            };
            cur_phase *= rot;
            symbols.push(cur_phase);
        }
    } else {
        for b in bits {
            if b == 0 {
                cur_phase = -cur_phase;
            }
            symbols.push(cur_phase);
        }
    }

    let mut out = Vec::with_capacity(symbols.len() * sps);
    let mut carrier_phase = 0.0f32;
    for w in symbols.windows(2) {
        let s0 = w[0];
        let s1 = w[1];
        for n in 0..sps {
            // G3PLX raised-cosine baseband transition envelope eliminates key clicks
            let shape = 0.5 * (1.0 - (PI * (n as f32) / (sps as f32)).cos());
            let bb = s0 * (1.0 - shape) + s1 * shape;
            let (sin_c, cos_c) = carrier_phase.sin_cos();
            out.push(0.65 * (bb.re * cos_c - bb.im * sin_c));
            carrier_phase += TAU * af_hz / SR;
            if carrier_phase >= TAU {
                carrier_phase -= TAU;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_bpsk31_bpsk63_and_qpsk63_varicode_over_12khz_audio() {
        for (mode, freq, msg) in [
            (PskSubMode::Bpsk31, 1485.0, "CQ CQ DE OM7TEK JN98 PSE K\n"),
            (PskSubMode::Bpsk63, 1020.0, "OM7TEK DE OK1ABC 599 73\n"),
            (PskSubMode::Qpsk63, 1750.0, "CQ DX DE OM7TEK QPSK63\n"),
        ] {
            let wav = modulate_psk_test_12k(mode, freq, msg);
            let mut demod = PskChannelDemod::new(mode, freq + 3.5); // +3.5 Hz initial tuning offset to test Costas AFC!
            let lines = demod.process_12k(&wav);
            let joined = format!("{} {}", lines.join(" "), demod.live_text);
            assert!(
                joined.contains(msg.trim()),
                "failed {mode:?}: expected '{}', got '{joined}'",
                msg.trim()
            );
        }
    }
}
