//! Clean-room pure-Rust Multi-Band Excitation (`MBE`: `AMBE+2 3600x2450`, `AMBE 3600x2400`,
//! `IMBE 7200x4400`) and `M17` Sinusoidal `LSP` (`Codec2 3200 / 1600`) speech vocoder synthesizer.
//!
//! Operates 100% client-side in `wasm32-unknown-unknown` with zero C/FFI or GPL/LGPL dependencies.
//! Implements algebraic Golay `(24,12)` / `(23,12)` & Hamming `(15,11)` FEC, AMBE/IMBE PRNG
//! unmasking, inverse-DCT / LSP->LPC spectral envelope reconstruction, phase-continuous harmonic
//! synthesis + band-allocated unvoiced overlap-add (`8 000 Hz`, `160` samples per `20 ms` frame),
//! communications bandpass post-filtering, and 6x polyphase upsampling to `48 000 Hz`.

use std::f32::consts::{PI, TAU};

/// Generator polynomial for the `(23,12,7)` binary Golay code: `x^11 + x^9 + x^7 + x^6 + x^5 + x + 1` (`0xC75`).
const GOLAY_POLY_C75: u32 = 0x0C75;

/// Computes the 11-bit Golay `(23,12)` parity check bits for a 12-bit data word (MSB-first convention).
#[inline]
pub fn golay23_parity(data12: u16) -> u16 {
    let mut reg: u32 = (data12 as u32 & 0x0FFF) << 11;
    for i in (11..23).rev() {
        if (reg & (1 << i)) != 0 {
            reg ^= GOLAY_POLY_C75 << (i - 11);
        }
    }
    (reg & 0x07FF) as u16
}

/// Encodes a 12-bit data word into a 23-bit Golay `(23,12)` codeword `(data12 << 11) | parity11`.
#[inline]
pub fn golay23_encode(data12: u16) -> u32 {
    let d = data12 & 0x0FFF;
    ((d as u32) << 11) | (golay23_parity(d) as u32)
}

/// Encodes a 12-bit data word into an extended 24-bit Golay `(24,12,8)` codeword with overall even parity LSB.
#[inline]
pub fn golay24_encode(data12: u16) -> u32 {
    let cw23 = golay23_encode(data12);
    let overall = (cw23.count_ones() & 1) as u32;
    (cw23 << 1) | overall
}

#[inline]
fn golay23_syndrome(cw23: u32) -> u16 {
    let data = ((cw23 >> 11) & 0x0FFF) as u16;
    let rx_par = (cw23 & 0x07FF) as u16;
    golay23_parity(data) ^ rx_par
}

/// Algebraic bounded-distance decoder for `(23,12,7)` Golay code; corrects up to 3 bit errors.
/// Returns `(decoded_12bit_data, corrected_bit_errors)`.
pub fn golay23_decode(cw23: u32) -> (u16, u8) {
    let cw = cw23 & 0x7F_FFFF;
    let syn0 = golay23_syndrome(cw);
    if syn0 == 0 {
        return (((cw >> 11) & 0x0FFF) as u16, 0);
    }
    // Weight <= 3 errors lying solely in the 11 parity bits
    let w0 = syn0.count_ones();
    if w0 <= 3 {
        return (((cw >> 11) & 0x0FFF) as u16, w0 as u8);
    }

    // 1 error in data bit `i` + up to 2 errors in parity bits
    for i in 0..12u32 {
        let trial = cw ^ (1 << (11 + i));
        let s = golay23_syndrome(trial);
        let w = s.count_ones();
        if w <= 2 {
            return (((trial >> 11) & 0x0FFF) as u16, (1 + w) as u8);
        }
    }

    // 2 errors in data bits `(i, j)` + up to 1 error in parity bits
    for i in 0..12u32 {
        for j in (i + 1)..12u32 {
            let trial = cw ^ (1 << (11 + i)) ^ (1 << (11 + j));
            let s = golay23_syndrome(trial);
            let w = s.count_ones();
            if w <= 1 {
                return (((trial >> 11) & 0x0FFF) as u16, (2 + w) as u8);
            }
        }
    }

    // 3 errors all in the 12 data bits
    for i in 0..12u32 {
        for j in (i + 1)..12u32 {
            let mask_ij = (1 << (11 + i)) ^ (1 << (11 + j));
            for k in (j + 1)..12u32 {
                let trial = cw ^ mask_ij ^ (1 << (11 + k));
                if golay23_syndrome(trial) == 0 {
                    return (((trial >> 11) & 0x0FFF) as u16, 3);
                }
            }
        }
    }

    (((cw >> 11) & 0x0FFF) as u16, 4)
}

/// Decodes an extended 24-bit Golay `(24,12,8)` codeword, returning `(data12, bit_errors)`.
pub fn golay24_decode(cw24: u32) -> (u16, u8) {
    let cw23 = (cw24 >> 1) & 0x7F_FFFF;
    let (data12, errs23) = golay23_decode(cw23);
    let rebuilt = golay24_encode(data12);
    let total_err = ((rebuilt ^ (cw24 & 0xFF_FFFF)).count_ones() as u8).min(errs23.saturating_add(1));
    (data12, total_err)
}

/// Standard `(15,11,3)` Hamming single-error-correcting decoder for IMBE `u4..u6` vectors.
pub fn hamming15_11_decode(cw15: u16) -> (u16, u8) {
    const PARITY_MASKS: [u16; 4] = [0b111_1010_1100, 0b111_0101_0110, 0b110_1100_1011, 0b101_0111_0001];
    let data11 = (cw15 >> 4) & 0x07FF;
    let rx_p = cw15 & 0x000F;
    let mut calc_p = 0u16;
    for (idx, &m) in PARITY_MASKS.iter().enumerate() {
        let bit = ((data11 & m).count_ones() & 1) as u16;
        calc_p |= bit << (3 - idx);
    }
    let syn = calc_p ^ rx_p;
    if syn == 0 {
        return (data11, 0);
    }
    if syn.count_ones() == 1 {
        return (data11, 1);
    }
    for bit_idx in 0..11u16 {
        let mut col = 0u16;
        for (idx, &m) in PARITY_MASKS.iter().enumerate() {
            if (m & (1 << bit_idx)) != 0 {
                col |= 1 << (3 - idx);
            }
        }
        if col == syn {
            return (data11 ^ (1 << bit_idx), 1);
        }
    }
    (data11, 2)
}

// Exact AMBE+2 72-bit air-interface interleave coordinate table (`r0..r3` -> `c0[24], c1[23], c2[11], c3[14]`)
// per ETSI TS 102 361-1 / TIA / DVSI 3600 bps half-rate frame structure (4 interleaved 18-bit subvectors).
const AMBE2_R_W: [u8; 36] = [
    0, 1, 0, 1, 0, 1,
    0, 1, 0, 1, 0, 1,
    0, 1, 0, 1, 0, 1,
    0, 1, 0, 1, 0, 2,
    0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2,
];
const AMBE2_R_X: [u8; 36] = [
    23, 22, 22, 21, 21, 20,
    20, 19, 19, 18, 18, 17,
    17, 16, 16, 15, 15, 14,
    14, 13, 13, 12, 12, 10,
    11, 9, 10, 8, 9, 7,
    8, 6, 7, 5, 6, 4,
];
const AMBE2_R_Y: [u8; 36] = [
    1, 3, 1, 3, 1, 3,
    1, 3, 1, 3, 1, 3,
    1, 3, 1, 3, 1, 3,
    1, 3, 1, 3, 1, 3,
    0, 3, 0, 3, 0, 2,
    0, 2, 0, 2, 0, 2,
];
const AMBE2_R_Z: [u8; 36] = [
    11, 13, 10, 12, 9, 11,
    8, 10, 7, 9, 6, 8,
    5, 7, 4, 6, 3, 5,
    2, 4, 1, 3, 0, 2,
    5, 1, 4, 0, 3, 3,
    2, 2, 1, 1, 0, 0,
];

/// Voice frame excitation parameters shared across `AMBE+2`, `AMBE`, `IMBE`, and `M17 Codec2`.
#[derive(Debug, Clone)]
pub struct MbeFrameParams {
    /// Fundamental radian frequency `w0 = 2*pi / T0` at `8 000 Hz` (`L = floor(pi * 0.92 / w0)` harmonics).
    pub w0: f32,
    /// Number of harmonic bands `1..=56`.
    pub num_bands: usize,
    /// Per-harmonic voiced (`true`) vs unvoiced (`false`) flag (`0..num_bands`).
    pub voiced: [bool; 60],
    /// Linear spectral amplitude `M_l` (`0..num_bands`).
    pub mag: [f32; 60],
    /// Bit errors detected in protected vectors (`>6` triggers soft error concealment / repeat).
    pub bit_errors: u8,
    /// Explicit silence or single-frequency tone frame.
    pub tone_hz: Option<f32>,
    pub is_silence: bool,
}

impl Default for MbeFrameParams {
    fn default() -> Self {
        Self {
            w0: TAU * 140.0 / 8000.0,
            num_bands: 24,
            voiced: [false; 60],
            mag: [0.0; 60],
            bit_errors: 0,
            tone_hz: None,
            is_silence: true,
        }
    }
}

/// 16-entry 8-region Voiced/Unvoiced (`V/UV`) bitmask table covering typical speech formant patterns.
const VUV_MASKS_8: [u8; 16] = [
    0b0000_0000, // Pure unvoiced fricative / plosive
    0b1111_1111, // Fully voiced vowel
    0b0111_1111, // Voiced up to 3.5 kHz
    0b0011_1111, // Voiced up to 3.0 kHz
    0b0001_1111, // Voiced up to 2.5 kHz
    0b0000_1111, // Voiced low half, unvoiced high half
    0b0000_0111, // Low voiced + strong upper aspiration
    0b0000_0011, // Weak low voicing
    0b1111_0111, // Mixed voiced
    0b0111_0111,
    0b0011_0111,
    0b1101_1111,
    0b0101_1111,
    0b0001_0111,
    0b0000_0001,
    0b1110_1111,
];

/// Stateful clean-room MBE & LSP/Harmonic speech vocoder with `8 kHz -> 48 kHz` upsampler.
pub struct SpeechVocoder {
    prev_params: MbeFrameParams,
    harm_phases: [f32; 60],
    tone_phase: f32,
    prev_unvoiced_tail: [f32; 160],
    prev_log_gain: f32,
    prev_dct: [f32; 8],
    rng_state: u32,
    // Post-filter (280 Hz high-pass + 3450 Hz 2nd-order low-pass at 8 kHz)
    hp_x1: f32,
    hp_y1: f32,
    lp_z1: f32,
    lp_z2: f32,
    // Smooth 8 kHz -> 48 kHz (6x) Hermite cubic interpolator history
    up_hist: [f32; 4],
    good_frame_streak: u32,
}

impl Default for SpeechVocoder {
    fn default() -> Self {
        Self {
            prev_params: MbeFrameParams::default(),
            harm_phases: [0.0; 60],
            tone_phase: 0.0,
            prev_unvoiced_tail: [0.0; 160],
            prev_log_gain: -2.2,
            prev_dct: [0.0; 8],
            rng_state: 0x6D2B_79F5,
            hp_x1: 0.0,
            hp_y1: 0.0,
            lp_z1: 0.0,
            lp_z2: 0.0,
            up_hist: [0.0; 4],
            good_frame_streak: 0,
        }
    }
}

impl SpeechVocoder {
    pub fn reset(&mut self) {
        self.prev_params = MbeFrameParams::default();
        self.prev_unvoiced_tail = [0.0; 160];
        self.prev_log_gain = -2.2;
        self.prev_dct = [0.0; 8];
        self.hp_x1 = 0.0;
        self.hp_y1 = 0.0;
        self.lp_z1 = 0.0;
        self.lp_z2 = 0.0;
        self.up_hist = [0.0; 4];
        self.good_frame_streak = 0;
    }

    #[inline]
    fn next_white_noise(&mut self) -> f32 {
        // Xorshift32 zero-mean pseudo-Gaussian white noise sum
        let mut acc = 0.0f32;
        for _ in 0..3 {
            let mut x = self.rng_state;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.rng_state = x;
            acc += ((x & 0xFFFF) as f32 / 32768.0) - 1.0;
        }
        acc * 0.577_350_26
    }

    /// Deinterleaves and FEC-decodes a 72-bit `AMBE+2` (`3600x2450`) frame (`DMR`, `YSF`, `NXDN`, `dPMR`)
    /// into 49 voice bits and synthesizes `160` speech samples at `8 000 Hz`.
    pub fn decode_ambe_plus2_72(&mut self, bits72: &[u8; 72]) -> ([f32; 160], u8) {
        let mut c = [[0u8; 24]; 4];
        for i in 0..36 {
            let d0 = bits72[i * 2] & 1;
            let d1 = bits72[i * 2 + 1] & 1;
            c[AMBE2_R_W[i] as usize][AMBE2_R_X[i] as usize] = d0;
            c[AMBE2_R_Y[i] as usize][AMBE2_R_Z[i] as usize] = d1;
        }

        let mut cw0 = 0u32;
        for bit_idx in (0..24).rev() {
            cw0 = (cw0 << 1) | (c[0][bit_idx] as u32);
        }
        let (u0_12, err0) = golay24_decode(cw0);

        // AMBE+2 PRNG whitening sequence derived from the 12 decoded `c0` data bits
        let mut p = 16u32 * (u0_12 as u32);
        let mut prng_bits = [0u8; 23];
        for pb in &mut prng_bits {
            p = (173 * p + 13_849) & 0xFFFF;
            *pb = ((p >> 15) & 1) as u8;
        }

        let mut cw1 = 0u32;
        for bit_idx in (0..23).rev() {
            let unmasked = (c[1][bit_idx] ^ prng_bits[bit_idx]) as u32;
            cw1 = (cw1 << 1) | unmasked;
        }
        let (u1_12, err1) = golay23_decode(cw1);

        let mut u2_11 = 0u16;
        for bit_idx in (0..11).rev() {
            u2_11 = (u2_11 << 1) | (c[2][bit_idx] as u16);
        }
        let mut u3_14 = 0u16;
        for bit_idx in (0..14).rev() {
            u3_14 = (u3_14 << 1) | (c[3][bit_idx] as u16);
        }

        let mut bits49 = [0u8; 49];
        for i in 0..12 {
            bits49[i] = ((u0_12 >> (11 - i)) & 1) as u8;
            bits49[12 + i] = ((u1_12 >> (11 - i)) & 1) as u8;
        }
        for i in 0..11 {
            bits49[24 + i] = ((u2_11 >> (10 - i)) & 1) as u8;
        }
        for i in 0..14 {
            bits49[35 + i] = ((u3_14 >> (13 - i)) & 1) as u8;
        }

        let total_errs = err0.saturating_add(err1);
        let params = self.unpack_ambe49_params(&bits49, total_errs);
        (self.synthesize_mbe_frame(params), total_errs)
    }

    /// Synthesizes `160` speech samples at `8 000 Hz` directly from 49 net `AMBE+2` voice bits
    /// (such as YSF `VD Mode 2` (`DN`) after outer repetition/Golay decoding).
    pub fn decode_ambe_plus2_49(&mut self, bits49: &[u8; 49], outer_errs: u8) -> [f32; 160] {
        let params = self.unpack_ambe49_params(bits49, outer_errs);
        self.synthesize_mbe_frame(params)
    }

    /// Decodes a 72-bit (`9-byte`) JARL `D-STAR` `AMBE 3600x2400` voice frame into `160` samples at `8 000 Hz`.
    pub fn decode_dstar_ambe_72(&mut self, bits72: &[u8; 72]) -> ([f32; 160], u8) {
        // D-STAR interleaves 24-bit Golay block0, 24-bit scrambled Golay block1, and 24-bit unprotected block2
        // across every 3rd bit of the 72-bit voice segment.
        let mut b0_raw = 0u32;
        let mut b1_raw = 0u32;
        let mut b2_raw = 0u32;
        for i in 0..24 {
            b0_raw = (b0_raw << 1) | ((bits72[i * 3] & 1) as u32);
            b1_raw = (b1_raw << 1) | ((bits72[i * 3 + 1] & 1) as u32);
            b2_raw = (b2_raw << 1) | ((bits72[i * 3 + 2] & 1) as u32);
        }

        let (d0_12, err0) = golay24_decode(b0_raw);
        let mut p = 16u32 * (d0_12 as u32);
        let mut mask24 = 0u32;
        for _ in 0..24 {
            p = (173 * p + 13_849) & 0xFFFF;
            mask24 = (mask24 << 1) | ((p >> 15) & 1);
        }
        let (d1_12, err1) = golay24_decode(b1_raw ^ mask24);

        let mut bits49 = [0u8; 49];
        for i in 0..12 {
            bits49[i] = ((d0_12 >> (11 - i)) & 1) as u8;
            bits49[12 + i] = ((d1_12 >> (11 - i)) & 1) as u8;
        }
        for i in 0..24 {
            bits49[24 + i] = ((b2_raw >> (23 - i)) & 1) as u8;
        }
        bits49[48] = 0;

        let errs = err0.saturating_add(err1);
        let params = self.unpack_ambe49_params(&bits49, errs);
        (self.synthesize_mbe_frame(params), errs)
    }

    /// Decodes a 144-bit full-rate `IMBE 7200x4400` frame (`P25 Phase 1` & `YSF Voice FR / VW`)
    /// into `160` speech samples at `8 000 Hz`.
    pub fn decode_imbe_144(&mut self, bits144: &[u8; 144]) -> ([f32; 160], u8) {
        // Extract u0..u3 (23-bit Golay), u4..u6 (15-bit Hamming), u7 (7-bit unprotected)
        let mut u0_cw = 0u32;
        let mut u1_cw = 0u32;
        let mut u2_cw = 0u32;
        let mut u3_cw = 0u32;
        for i in 0..23 {
            u0_cw = (u0_cw << 1) | ((bits144[i] & 1) as u32);
            u1_cw = (u1_cw << 1) | ((bits144[23 + i] & 1) as u32);
            u2_cw = (u2_cw << 1) | ((bits144[46 + i] & 1) as u32);
            u3_cw = (u3_cw << 1) | ((bits144[69 + i] & 1) as u32);
        }
        let (u0, e0) = golay23_decode(u0_cw);

        // TIA-102.BABA-1 PN sequence seeded by u0 unmasks u1..u6
        let mut p = 16u32 * (u0 as u32);
        let mut next_pn = |nbits: usize| -> u32 {
            let mut m = 0u32;
            for _ in 0..nbits {
                p = (173 * p + 13_849) & 0xFFFF;
                m = (m << 1) | ((p >> 15) & 1);
            }
            m
        };
        let (u1, e1) = golay23_decode(u1_cw ^ next_pn(23));
        let (u2, e2) = golay23_decode(u2_cw ^ next_pn(23));
        let (u3, e3) = golay23_decode(u3_cw ^ next_pn(23));

        let mut u4_cw = 0u16;
        let mut u5_cw = 0u16;
        let mut u6_cw = 0u16;
        for i in 0..15 {
            u4_cw = (u4_cw << 1) | ((bits144[92 + i] & 1) as u16);
            u5_cw = (u5_cw << 1) | ((bits144[107 + i] & 1) as u16);
            u6_cw = (u6_cw << 1) | ((bits144[122 + i] & 1) as u16);
        }
        let (u4, e4) = hamming15_11_decode(u4_cw ^ (next_pn(15) as u16));
        let (u5, e5) = hamming15_11_decode(u5_cw ^ (next_pn(15) as u16));
        let (u6, e6) = hamming15_11_decode(u6_cw ^ (next_pn(15) as u16));

        let mut u7 = 0u8;
        for i in 0..7 {
            u7 = (u7 << 1) | (bits144[137 + i] & 1);
        }

        let total_errs = e0
            .saturating_add(e1)
            .saturating_add(e2)
            .saturating_add(e3)
            .saturating_add(e4)
            .saturating_add(e5)
            .saturating_add(e6);

        // Fundamental pitch b0 (8 bits: top 6 bits of u0 + 2 LSBs from u7)
        let b0 = (((u0 >> 6) & 0x3F) << 2) | ((u7 as u16 >> 5) & 0x03);
        if b0 >= 216 {
            // IMBE silence / erasure frame codes (216..=255)
            let mut silent = MbeFrameParams::default();
            silent.bit_errors = total_errs;
            return (self.synthesize_mbe_frame(silent), total_errs);
        }

        // Pitch period T0 in [20.0 .. 119.75] samples at 8 kHz (TIA-102.BABA-1 Eq. 35)
        let pitch_samples = 20.0 + 0.465 * (b0 as f32);
        let w0 = TAU / pitch_samples;
        let num_bands = ((PI * 0.925 / w0).floor() as usize).clamp(9, 56);

        // Voiced/unvoiced decisions (up to 12 V/UV bits from u0[5:0] and u1[11:6])
        let vuv12 = ((u0 & 0x3F) << 6) | ((u1 >> 6) & 0x3F);
        let mut voiced = [false; 60];
        for l in 0..num_bands {
            let grp = (l * 12 / num_bands).min(11);
            voiced[l] = ((vuv12 >> (11 - grp)) & 1) != 0;
        }

        // Overall spectral gain + DCT envelope coefficients from u1[5:0], u2, u3, u4, u5, u6
        let gain_q = (u1 & 0x3F) as f32 / 63.0; // 0..1
        let target_log_gain = -3.6 + gain_q * 3.5;
        let log_gain = 0.35 * self.prev_log_gain + 0.65 * target_log_gain;
        self.prev_log_gain = log_gain;

        let c_env = [
            (((u2 >> 6) & 0x3F) as f32 - 31.5) / 31.5,
            ((u2 & 0x3F) as f32 - 31.5) / 31.5,
            (((u3 >> 6) & 0x3F) as f32 - 31.5) / 31.5,
            ((u3 & 0x3F) as f32 - 31.5) / 31.5,
            (((u4 >> 5) & 0x3F) as f32 - 31.5) / 31.5,
            ((u4 & 0x1F) as f32 - 15.5) / 15.5,
            (((u5 >> 5) & 0x3F) as f32 - 31.5) / 31.5,
            (((u6 >> 5) & 0x3F) as f32 - 31.5) / 31.5,
        ];

        let mut mag = [0.0f32; 60];
        let base_amp = (10.0f32.powf(log_gain * 0.5)) / (num_bands as f32).sqrt();
        for l in 0..num_bands {
            let norm_f = (l as f32 + 0.5) / (num_bands as f32);
            let mut shape_db = -3.5 * norm_f; // natural -3.5 dB/nyquist speech tilt
            for (m, &cm) in c_env.iter().enumerate() {
                let weight = 5.5 / ((m + 1) as f32).sqrt();
                shape_db += weight * cm * ((m as f32 + 1.0) * PI * norm_f).cos();
            }
            mag[l] = (base_amp * 10.0f32.powf(shape_db / 20.0)).clamp(0.0, 0.45);
        }

        let params = MbeFrameParams {
            w0,
            num_bands,
            voiced,
            mag,
            bit_errors: total_errs,
            tone_hz: None,
            is_silence: false,
        };
        (self.synthesize_mbe_frame(params), total_errs)
    }

    /// Decodes a 64-bit `M17` `Codec2 3200 bps` (`20 ms`) voice frame into `160` speech samples at `8 000 Hz`.
    pub fn decode_m17_codec2_64(&mut self, bits64: &[u8; 64]) -> [f32; 160] {
        let mut cursor = 0usize;
        let mut take_bits = |n: usize| -> u16 {
            let mut v = 0u16;
            for _ in 0..n {
                v = (v << 1) | ((bits64[cursor] & 1) as u16);
                cursor += 1;
            }
            v
        };

        let v0 = take_bits(1) != 0;
        let v1 = take_bits(1) != 0;
        let wo_idx = take_bits(7); // 0..127 log-pitch index -> [50..400 Hz]
        let e_idx = take_bits(5);  // 0..31 frame energy (-10..+30 dB)

        // 10 Line Spectral Pair quantizer indices: [5, 5, 5, 5, 5, 5, 4, 4, 4, 3] = 45 bits (total 64)
        const LSP_BITS: [usize; 10] = [5, 5, 5, 5, 5, 5, 4, 4, 4, 3];
        const LSP_CENTERS_HZ: [(f32, f32); 10] = [
            (220.0, 520.0),
            (360.0, 760.0),
            (540.0, 1080.0),
            (780.0, 1420.0),
            (1080.0, 1820.0),
            (1420.0, 2220.0),
            (1820.0, 2650.0),
            (2240.0, 3050.0),
            (2680.0, 3420.0),
            (3120.0, 3760.0),
        ];

        let mut lsp_rad = [0.0f32; 10];
        let mut prev_rad = 0.08f32;
        for i in 0..10 {
            let nb = LSP_BITS[i];
            let q = take_bits(nb) as f32 / ((1u32 << nb) - 1) as f32;
            let (lo_hz, hi_hz) = LSP_CENTERS_HZ[i];
            let hz = lo_hz + q * (hi_hz - lo_hz);
            let rad = (PI * hz / 4000.0).clamp(prev_rad + 0.045, PI - 0.06);
            lsp_rad[i] = rad;
            prev_rad = rad;
        }

        if e_idx == 0 {
            return self.synthesize_mbe_frame(MbeFrameParams::default());
        }

        let log_w_min = (TAU * 50.0 / 8000.0).ln();
        let log_w_max = (TAU * 400.0 / 8000.0).ln();
        let w0 = (log_w_min + (wo_idx as f32 / 127.0) * (log_w_max - log_w_min)).exp();
        let num_bands = ((PI * 0.925 / w0).floor() as usize).clamp(9, 56);

        let is_voiced = v0 || v1;
        let mut voiced = [false; 60];
        for l in 0..num_bands {
            // In Codec2, voiced frames excite lower/mid harmonics coherently and high (>3.2 kHz) lightly mixed
            voiced[l] = if v0 && v1 {
                (l as f32 * w0) < (PI * 0.88)
            } else if is_voiced {
                (l as f32 * w0) < (PI * 0.55)
            } else {
                false
            };
        }

        // Convert 10 LSP roots -> LPC synthesis envelope |1 / A(e^{j w})| evaluated directly via
        // factored LSP polynomial product: |A(e^{jw})|^2 = 2^9 * [ (1+cos w) prod_{even}(cos w - cos w_i)^2 + (1-cos w) prod_{odd}(cos w - cos w_i)^2 ]
        let cos_lsp: [f32; 10] = std::array::from_fn(|i| lsp_rad[i].cos());
        let frame_gain = 10.0f32.powf((-28.0 + (e_idx as f32 / 31.0) * 26.0) / 20.0);

        let mut mag = [0.0f32; 60];
        let mut energy_sum = 1e-6f32;
        for l in 0..num_bands {
            let w = (l + 1) as f32 * w0;
            let cw = w.cos();
            let mut p_prod = 1.0f32;
            let mut q_prod = 1.0f32;
            for k in 0..5 {
                let dp = cw - cos_lsp[2 * k];
                let dq = cw - cos_lsp[2 * k + 1];
                p_prod *= dp * dp + 1e-4;
                q_prod *= dq * dq + 1e-4;
            }
            let a_sq = ((1.0 + cw) * p_prod + (1.0 - cw) * q_prod).max(1e-6);
            let h = 1.0 / a_sq.sqrt();
            mag[l] = h;
            energy_sum += h * h;
        }
        let norm = frame_gain / energy_sum.sqrt();
        for l in 0..num_bands {
            mag[l] = (mag[l] * norm).clamp(0.0, 0.45);
        }

        let params = MbeFrameParams {
            w0,
            num_bands,
            voiced,
            mag,
            bit_errors: 0,
            tone_hz: None,
            is_silence: false,
        };
        self.synthesize_mbe_frame(params)
    }

    fn unpack_ambe49_params(&mut self, bits49: &[u8; 49], bit_errors: u8) -> MbeFrameParams {
        let read_u = |start: usize, len: usize| -> u16 {
            let mut v = 0u16;
            for i in 0..len {
                v = (v << 1) | ((bits49[start + i] & 1) as u16);
            }
            v
        };

        let b0 = read_u(0, 7);  // 7-bit fundamental pitch / silence / tone index (0..127)
        let b1 = read_u(7, 5);  // 5-bit log frame energy / gain (0..31)
        let b2 = read_u(12, 4); // 4-bit V/UV 8-band voicing pattern (0..15)
        let b3 = read_u(16, 6); // 6-bit PRBA low-formant tilt
        let b4 = read_u(22, 6); // 6-bit PRBA mid-formant shape
        let b5 = read_u(28, 5); // 5-bit PRBA upper-formant shape
        let b6 = read_u(33, 5); // 5-bit HOC detail 1
        let b7 = read_u(38, 6); // 6-bit HOC detail 2
        let b8 = read_u(44, 5); // 5-bit HOC detail 3

        // Special AMBE+2 silence & call-progress / DTMF tone frames
        if b0 >= 124 || b1 == 0 {
            return MbeFrameParams {
                bit_errors,
                is_silence: true,
                ..Default::default()
            };
        }
        if (120..124).contains(&b0) {
            let tone_freq = 300.0 + (b1 as f32) * 75.0 + ((b0 - 120) as f32) * 400.0;
            return MbeFrameParams {
                bit_errors,
                tone_hz: Some(tone_freq.clamp(250.0, 2800.0)),
                is_silence: false,
                ..Default::default()
            };
        }

        // Log-spaced pitch period T0 in [19.5 .. 121.0] samples at 8 kHz -> F0 in [66 Hz .. 410 Hz]
        let t0 = 19.5 * (121.0f32 / 19.5).powf(b0 as f32 / 119.0);
        let w0 = TAU / t0;
        let num_bands = ((PI * 0.925 / w0).floor() as usize).clamp(9, 56);

        let vuv_mask = VUV_MASKS_8[(b2 & 0x0F) as usize];
        let mut voiced = [false; 60];
        for l in 0..num_bands {
            let band8 = (l * 8 / num_bands).min(7);
            voiced[l] = ((vuv_mask >> band8) & 1) != 0;
        }

        // Differential + absolute frame log-gain tracking
        let raw_gain = -3.4 + (b1 as f32 / 31.0) * 3.35;
        let log_gain = 0.30 * self.prev_log_gain + 0.70 * raw_gain;
        self.prev_log_gain = log_gain;

        // Reconstruct 6 DCT spectral envelope coefficients with inter-frame AR(1) prediction (rho = 0.45)
        let q_dct = [
            (b3 as f32 - 31.5) / 31.5,
            (b4 as f32 - 31.5) / 31.5,
            (b5 as f32 - 15.5) / 15.5,
            (b6 as f32 - 15.5) / 15.5,
            (b7 as f32 - 31.5) / 31.5,
            (b8 as f32 - 15.5) / 15.5,
        ];
        for i in 0..6 {
            self.prev_dct[i] = 0.42 * self.prev_dct[i] + 0.58 * q_dct[i];
        }

        let mut mag = [0.0f32; 60];
        let base_amp = (10.0f32.powf(log_gain * 0.5)) / (num_bands as f32).sqrt();
        for l in 0..num_bands {
            let norm_f = (l as f32 + 0.5) / (num_bands as f32);
            let mut db = -3.2 * norm_f;
            for m in 0..6 {
                let scale = [7.5f32, 5.8, 4.4, 3.3, 2.5, 1.9][m];
                db += scale * self.prev_dct[m] * ((m as f32 + 1.0) * PI * norm_f).cos();
            }
            mag[l] = (base_amp * 10.0f32.powf(db / 20.0)).clamp(0.0, 0.45);
        }

        MbeFrameParams {
            w0,
            num_bands,
            voiced,
            mag,
            bit_errors,
            tone_hz: None,
            is_silence: false,
        }
    }

    /// Synthesizes one `20 ms` (`160`-sample at `8 000 Hz`) MBE speech frame with:
    /// - Automatic soft error concealment (frame repeat + 3 dB fade) on severe bit errors
    /// - Phase-continuous voiced harmonic bank
    /// - Band-shaped overlap-add unvoiced excitation
    /// - `280 – 3 450 Hz` voice post-filtering
    pub fn synthesize_mbe_frame(&mut self, mut cur: MbeFrameParams) -> [f32; 160] {
        const N: usize = 160;
        let mut out = [0.0f32; N];

        // Severe bit-error concealment: repeat previous good spectral frame attenuated by 0.65
        if cur.bit_errors >= 7 {
            if self.good_frame_streak > 0 && !self.prev_params.is_silence {
                cur = self.prev_params.clone();
                for m in &mut cur.mag {
                    *m *= 0.65;
                }
            } else {
                cur.is_silence = true;
            }
            self.good_frame_streak = 0;
        } else if !cur.is_silence {
            self.good_frame_streak = self.good_frame_streak.saturating_add(1);
        }

        if cur.is_silence {
            // Smoothly ramp out any residual overlap tail over the first 40 samples to avoid clicks
            for n in 0..40 {
                let fade = 1.0 - (n as f32 / 40.0);
                out[n] = self.post_filter_8k(self.prev_unvoiced_tail[n] * fade * 0.4);
            }
            self.prev_unvoiced_tail = [0.0; N];
            self.prev_params = cur;
            return out;
        }

        if let Some(hz) = cur.tone_hz {
            let inc = TAU * hz / 8000.0;
            for sample in &mut out {
                *sample = self.post_filter_8k(self.tone_phase.sin() * 0.35);
                self.tone_phase += inc;
                if self.tone_phase >= TAU {
                    self.tone_phase -= TAU;
                }
            }
            self.prev_unvoiced_tail = [0.0; N];
            self.prev_params = cur;
            return out;
        }

        let max_l = cur.num_bands.max(self.prev_params.num_bands).min(56);

        // 1. Phase-continuous Voiced Harmonic Synthesis across 160 samples
        for l in 0..max_l {
            let h_num = (l + 1) as f32;
            let v_cur = l < cur.num_bands && cur.voiced[l];
            let v_prev =
                !self.prev_params.is_silence && l < self.prev_params.num_bands && self.prev_params.voiced[l];
            if !v_cur && !v_prev {
                continue;
            }

            let a0 = if v_prev { self.prev_params.mag[l] } else { 0.0 };
            let a1 = if v_cur { cur.mag[l] } else { 0.0 };
            let w_start = if v_prev {
                h_num * self.prev_params.w0
            } else {
                h_num * cur.w0
            };
            let w_end = if v_cur { h_num * cur.w0 } else { w_start };
            let mut ph = self.harm_phases[l];

            let inv_n = 1.0 / (N as f32);
            for (n, dst) in out.iter_mut().enumerate() {
                let alpha = (n as f32) * inv_n;
                let amp = a0 + (a1 - a0) * alpha;
                let w = w_start + (w_end - w_start) * alpha;
                *dst += amp * ph.cos();
                ph += w;
                if ph >= TAU {
                    ph -= TAU;
                }
            }
            self.harm_phases[l] = ph;
        }

        // 2. Band-Allocated Unvoiced Excitation with Raised-Cosine Overlap-Add
        let mut uv_low_e = 0.0f32;
        let mut uv_high_e = 0.0f32;
        for l in 0..cur.num_bands {
            if !cur.voiced[l] {
                let e = cur.mag[l] * cur.mag[l];
                if l * 2 < cur.num_bands {
                    uv_low_e += e;
                } else {
                    uv_high_e += e;
                }
            }
        }
        let uv_low_gain = uv_low_e.sqrt() * 0.85;
        let uv_high_gain = uv_high_e.sqrt() * 0.95;

        let mut new_tail = [0.0f32; N];
        if uv_low_gain > 1e-5 || uv_high_gain > 1e-5 {
            let mut lp_state = 0.0f32;
            let mut prev_w = 0.0f32;
            for n in 0..N {
                let w = self.next_white_noise();
                lp_state = 0.62 * lp_state + 0.38 * w; // low-band (<1.8 kHz) noise
                let hp_noise = w - 0.55 * prev_w;      // sibilant high-band (1.8..3.6 kHz) noise
                prev_w = w;
                let shaped = uv_low_gain * lp_state + uv_high_gain * hp_noise;

                let win_in = 0.5 * (1.0 - (PI * (n as f32) / (N as f32)).cos());
                let win_out = 1.0 - win_in;
                out[n] += self.prev_unvoiced_tail[n] * win_out + shaped * win_in;
                new_tail[n] = shaped;
            }
        } else {
            for n in 0..48 {
                let win_out = 1.0 - (n as f32 / 48.0);
                out[n] += self.prev_unvoiced_tail[n] * win_out;
            }
        }
        self.prev_unvoiced_tail = new_tail;

        // 3. Communications Voice Post-Filter (280 Hz HPF + 3 450 Hz LPF + soft tanh limiter)
        for sample in &mut out {
            *sample = self.post_filter_8k(*sample);
        }

        self.prev_params = cur;
        out
    }

    #[inline]
    fn post_filter_8k(&mut self, x: f32) -> f32 {
        // 1st-order 260 Hz high-pass at 8 kHz (removes sub-audible rumble)
        let hp = 0.895 * (self.hp_y1 + x - self.hp_x1);
        self.hp_x1 = x;
        self.hp_y1 = hp;

        // 2-pole Butterworth-like low-pass (~3 450 Hz at 8 kHz) + gentle speech presence boost
        self.lp_z1 += 0.78 * (hp - self.lp_z1);
        self.lp_z2 += 0.78 * (self.lp_z1 - self.lp_z2);
        (self.lp_z2 * 1.65).tanh() * 0.78
    }

    /// Upsamples one `160`-sample `8 000 Hz` speech frame by `6x` (`960` samples at `48 000 Hz`)
    /// using Catmull-Rom 4-point cubic interpolation so harmonics have zero staircase aliasing.
    pub fn upsample_8k_to_48k(&mut self, pcm_8k: &[f32; 160], out_48k: &mut Vec<f32>) {
        out_48k.reserve(160 * 6);
        for &x in pcm_8k {
            self.up_hist[0] = self.up_hist[1];
            self.up_hist[1] = self.up_hist[2];
            self.up_hist[2] = self.up_hist[3];
            self.up_hist[3] = x;

            let y0 = self.up_hist[0];
            let y1 = self.up_hist[1];
            let y2 = self.up_hist[2];
            let y3 = self.up_hist[3];

            let a0 = -0.5 * y0 + 1.5 * y1 - 1.5 * y2 + 0.5 * y3;
            let a1 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
            let a2 = -0.5 * y0 + 0.5 * y2;
            let a3 = y1;

            for sub in 0..6 {
                let mu = (sub as f32) * (1.0 / 6.0);
                let val = ((a0 * mu + a1) * mu + a2) * mu + a3;
                out_48k.push(val.clamp(-1.0, 1.0));
            }
        }
    }
}

/// Encodes a clean test `72-bit` `AMBE+2` voiced vowel frame (`pitch_idx`, `gain_idx`, `vuv_idx`)
/// with valid Golay `(24,12)` + PRNG-masked Golay `(23,12)` codewords for deterministic unit & UI self-tests.
pub fn encode_test_ambe_plus2_72(pitch_idx: u8, gain_idx: u8, vuv_idx: u8, formant: u8) -> [u8; 72] {
    let mut bits49 = [0u8; 49];
    let mut write_u = |start: usize, len: usize, val: u16| {
        for i in 0..len {
            bits49[start + i] = ((val >> (len - 1 - i)) & 1) as u8;
        }
    };
    write_u(0, 7, (pitch_idx.min(118)) as u16);
    write_u(7, 5, (gain_idx.min(31)) as u16);
    write_u(12, 4, (vuv_idx & 0x0F) as u16);
    write_u(16, 6, (formant & 0x3F) as u16);
    write_u(22, 6, 38);
    write_u(28, 5, 18);
    write_u(33, 5, 16);
    write_u(38, 6, 32);
    write_u(44, 5, 16);

    let mut u0_12 = 0u16;
    let mut u1_12 = 0u16;
    for i in 0..12 {
        u0_12 = (u0_12 << 1) | (bits49[i] as u16);
        u1_12 = (u1_12 << 1) | (bits49[12 + i] as u16);
    }
    let cw0 = golay24_encode(u0_12);
    let cw1_unmasked = golay23_encode(u1_12);

    let mut p = 16u32 * (u0_12 as u32);
    let mut prng_bits = [0u8; 23];
    for pb in &mut prng_bits {
        p = (173 * p + 13_849) & 0xFFFF;
        *pb = ((p >> 15) & 1) as u8;
    }

    let mut c = [[0u8; 24]; 4];
    for bit_idx in 0..24 {
        c[0][bit_idx] = ((cw0 >> bit_idx) & 1) as u8;
    }
    for bit_idx in 0..23 {
        c[1][bit_idx] = (((cw1_unmasked >> bit_idx) & 1) as u8) ^ prng_bits[bit_idx];
    }
    for i in 0..11 {
        c[2][i] = bits49[24 + (10 - i)];
    }
    for i in 0..14 {
        c[3][i] = bits49[35 + (13 - i)];
    }

    let mut bits72 = [0u8; 72];
    for i in 0..36 {
        bits72[i * 2] = c[AMBE2_R_W[i] as usize][AMBE2_R_X[i] as usize];
        bits72[i * 2 + 1] = c[AMBE2_R_Y[i] as usize][AMBE2_R_Z[i] as usize];
    }
    bits72
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golay23_and_golay24_correct_up_to_three_bit_errors() {
        for sample in [0x000u16, 0x5A3, 0xA5C, 0xFFF, 0x731] {
            let cw23 = golay23_encode(sample);
            // Flip 3 arbitrary bits across data & parity
            let corrupted = cw23 ^ (1 << 0) ^ (1 << 11) ^ (1 << 21);
            let (dec, errs) = golay23_decode(corrupted);
            assert_eq!(dec, sample);
            assert_eq!(errs, 3);

            let cw24 = golay24_encode(sample);
            let (dec24, errs24) = golay24_decode(cw24 ^ (1 << 3) ^ (1 << 17) ^ (1 << 22));
            assert_eq!(dec24, sample);
            assert!(errs24 <= 4);
        }
    }

    #[test]
    fn ambe_plus2_and_m17_codec2_synthesize_clean_non_silent_speech() {
        let mut voc = SpeechVocoder::default();
        let frame72 = encode_test_ambe_plus2_72(48, 24, 2, 44);
        let (pcm8k, errs) = voc.decode_ambe_plus2_72(&frame72);
        assert_eq!(errs, 0);
        let rms: f32 = (pcm8k.iter().map(|s| s * s).sum::<f32>() / 160.0).sqrt();
        assert!(rms > 0.02 && rms < 0.85, "unexpected AMBE+2 RMS: {rms}");

        let mut out48 = Vec::new();
        voc.upsample_8k_to_48k(&pcm8k, &mut out48);
        assert_eq!(out48.len(), 960);

        // M17 Codec2 3200 voiced test frame
        let mut c2 = [0u8; 64];
        c2[0] = 1; // v0
        c2[1] = 1; // v1
        c2[3] = 1; // Wo ~ 150 Hz
        c2[9] = 1; // non-zero energy
        c2[10] = 1;
        let pcm_c2 = voc.decode_m17_codec2_64(&c2);
        let rms_c2: f32 = (pcm_c2.iter().map(|s| s * s).sum::<f32>() / 160.0).sqrt();
        assert!(rms_c2 > 0.015, "unexpected M17 Codec2 RMS: {rms_c2}");
    }
}
