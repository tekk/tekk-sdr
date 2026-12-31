//! Official SSTV mode timing specifications (16 modes), procedural `OM7TEK` color-bar test-card
//! generator, `12 000 Hz` VIS + scanline SSTV audio modulator, and zero-dependency lossless PNG encoder.

use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::dsp::demod::DemodMode;

pub const SSTV_SR: f32 = 12_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SstvColorEncoding {
    /// Martin M1 / M2: `[Sync][Porch][G][Sep][B][Sep][R][Sep]`
    MartinGbr,
    /// Scottie S1 / S2 / DX (normalized after initial start sync): `[Sep][G][Sep][B][Sync][Porch][R]`
    ScottieGbr,
    /// Wraase SC2-180 & Pasokon P3: `[Sync][Porch][R][Sep][G][Sep][B][Porch]`
    SequentialRgb,
    /// PD 50 / 90 / 120 / 160 / 180 / 240 (2 lines per sync): `[Sync 20ms][Porch 2.08ms][Y0][R-Y][B-Y][Y1]`
    PdYcrcbPair,
    /// Robot 36 Color (`4:2:0`, alternating `R-Y` on even lines & `B-Y` on odd lines with `1500/2300 Hz` separator)
    Robot36Ycrcb,
    /// Robot 72 Color (`4:2:2`, `[Sync][Porch][Y][Sep][R-Y][Sep][B-Y]` on every line)
    Robot72Ycrcb,
    /// Robot 24 B/W (`320x240` monochrome `[Sync 7ms][Y 93ms]`)
    MonochromeBw,
}

/// All 16 supported Amateur HF, DX, and ISS/ARISS SSTV modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SstvMode {
    #[default]
    MartinM1,
    MartinM2,
    ScottieS1,
    ScottieS2,
    ScottieDx,
    Pd50,
    Pd90,
    Pd120,
    Pd160,
    Pd180,
    Pd240,
    Robot36,
    Robot72,
    Robot24Bw,
    WraaseSc2_180,
    PasokonP3,
}

/// User-facing mode selector (`Auto` VIS + Free-Run sync detection, or forced manual mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SstvModeSelection {
    #[default]
    Auto,
    Manual(SstvMode),
}

impl SstvModeSelection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (VIS + Free-Run Sync)",
            Self::Manual(m) => m.label(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SstvModeSpec {
    pub vis_code: u8,
    pub width: usize,
    pub height: usize,
    pub lines_per_block: usize,
    pub sync_ms: f32,
    pub porch_ms: f32,
    pub sep_ms: f32,
    /// Primary channel scan duration in milliseconds (`Y` for Robot, per-channel for RGB/PD).
    pub chan_ms: f32,
    /// Chroma scan duration in milliseconds (`R-Y` / `B-Y` for Robot 36/72; equals `chan_ms` otherwise).
    pub chroma_ms: f32,
    /// Exact total block duration in milliseconds (1 line for RGB/Robot72/BW/Robot36-single, 2 lines for PD).
    pub block_ms: f32,
    pub encoding: SstvColorEncoding,
}

impl SstvMode {
    pub const ALL: [SstvMode; 16] = [
        Self::MartinM1,
        Self::MartinM2,
        Self::ScottieS1,
        Self::ScottieS2,
        Self::ScottieDx,
        Self::Robot36,
        Self::Robot72,
        Self::Robot24Bw,
        Self::Pd50,
        Self::Pd90,
        Self::Pd120,
        Self::Pd160,
        Self::Pd180,
        Self::Pd240,
        Self::WraaseSc2_180,
        Self::PasokonP3,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MartinM1 => "Martin M1 (320×256 · 114s · VIS 44)",
            Self::MartinM2 => "Martin M2 (320×256 · 58s · VIS 40)",
            Self::ScottieS1 => "Scottie S1 (320×256 · 110s · VIS 60)",
            Self::ScottieS2 => "Scottie S2 (320×256 · 71s · VIS 56)",
            Self::ScottieDx => "Scottie DX (320×256 · 269s · VIS 76)",
            Self::Pd50 => "PD 50 (320×256 · 51s · VIS 93)",
            Self::Pd90 => "PD 90 (320×256 · 90s · VIS 99)",
            Self::Pd120 => "PD 120 (640×496 · 126s · ISS VIS 95)",
            Self::Pd160 => "PD 160 (512×400 · 161s · VIS 98)",
            Self::Pd180 => "PD 180 (640×496 · 187s · ISS VIS 96)",
            Self::Pd240 => "PD 240 (640×496 · 248s · VIS 97)",
            Self::Robot36 => "Robot 36 (320×240 · 36s · VIS 8)",
            Self::Robot72 => "Robot 72 (320×240 · 72s · VIS 12)",
            Self::Robot24Bw => "Robot 24 B/W (320×240 · 24s · VIS 10)",
            Self::WraaseSc2_180 => "Wraase SC2-180 (320×256 · 182s · VIS 55)",
            Self::PasokonP3 => "Pasokon P3 (640×496 · 203s · VIS 113)",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::MartinM1 => "Martin M1",
            Self::MartinM2 => "Martin M2",
            Self::ScottieS1 => "Scottie S1",
            Self::ScottieS2 => "Scottie S2",
            Self::ScottieDx => "Scottie DX",
            Self::Pd50 => "PD 50",
            Self::Pd90 => "PD 90",
            Self::Pd120 => "PD 120",
            Self::Pd160 => "PD 160",
            Self::Pd180 => "PD 180",
            Self::Pd240 => "PD 240",
            Self::Robot36 => "Robot 36",
            Self::Robot72 => "Robot 72",
            Self::Robot24Bw => "Robot 24BW",
            Self::WraaseSc2_180 => "SC2-180",
            Self::PasokonP3 => "Pasokon P3",
        }
    }

    pub fn file_slug(self) -> &'static str {
        match self {
            Self::MartinM1 => "MartinM1",
            Self::MartinM2 => "MartinM2",
            Self::ScottieS1 => "ScottieS1",
            Self::ScottieS2 => "ScottieS2",
            Self::ScottieDx => "ScottieDX",
            Self::Pd50 => "PD50",
            Self::Pd90 => "PD90",
            Self::Pd120 => "PD120",
            Self::Pd160 => "PD160",
            Self::Pd180 => "PD180",
            Self::Pd240 => "PD240",
            Self::Robot36 => "Robot36",
            Self::Robot72 => "Robot72",
            Self::Robot24Bw => "Robot24BW",
            Self::WraaseSc2_180 => "SC2_180",
            Self::PasokonP3 => "PasokonP3",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        let k = raw
            .trim()
            .to_ascii_lowercase()
            .replace(['-', '_', ' '], "");
        match k.as_str() {
            "martinm1" | "martin1" | "m1" => Some(Self::MartinM1),
            "martinm2" | "martin2" | "m2" => Some(Self::MartinM2),
            "scotties1" | "scottie1" | "s1" => Some(Self::ScottieS1),
            "scotties2" | "scottie2" | "s2" => Some(Self::ScottieS2),
            "scottiedx" | "sdx" => Some(Self::ScottieDx),
            "pd50" => Some(Self::Pd50),
            "pd90" => Some(Self::Pd90),
            "pd120" | "iss" => Some(Self::Pd120),
            "pd160" => Some(Self::Pd160),
            "pd180" => Some(Self::Pd180),
            "pd240" => Some(Self::Pd240),
            "robot36" | "r36" => Some(Self::Robot36),
            "robot72" | "r72" => Some(Self::Robot72),
            "robot24" | "robot24bw" | "bw24" => Some(Self::Robot24Bw),
            "wraasesc2180" | "sc2180" | "sc2" => Some(Self::WraaseSc2_180),
            "pasokonp3" | "p3" => Some(Self::PasokonP3),
            _ => None,
        }
    }

    /// Maps a 7-bit VIS code (`0..=127`) to its standard `SstvMode`.
    pub fn from_vis_code(vis7: u8) -> Option<Self> {
        match vis7 & 0x7F {
            44 => Some(Self::MartinM1),
            40 => Some(Self::MartinM2),
            60 => Some(Self::ScottieS1),
            56 => Some(Self::ScottieS2),
            76 => Some(Self::ScottieDx),
            93 => Some(Self::Pd50),
            99 => Some(Self::Pd90),
            95 => Some(Self::Pd120),
            98 => Some(Self::Pd160),
            96 => Some(Self::Pd180),
            97 => Some(Self::Pd240),
            8 => Some(Self::Robot36),
            12 => Some(Self::Robot72),
            2 | 6 | 10 | 14 => Some(Self::Robot24Bw),
            55 => Some(Self::WraaseSc2_180),
            113 => Some(Self::PasokonP3),
            _ => None,
        }
    }

    /// Matches a measured horizontal inter-sync period (in `ms`) + average sync pulse width (`ms`)
    /// for mid-transmission Free-Run auto-detection when the VIS header was missed!
    pub fn from_free_run_sync_period(period_ms: f32) -> Option<Self> {
        let mut best: Option<(Self, f32)> = None;
        for m in Self::ALL {
            let target = m.spec().block_ms;
            let rel_err = (period_ms - target).abs() / target;
            if rel_err <= 0.011 && best.map_or(true, |(_, b_err)| rel_err < b_err) {
                best = Some((m, rel_err));
            }
        }
        best.map(|(m, _)| m)
    }

    pub fn spec(self) -> SstvModeSpec {
        match self {
            Self::MartinM1 => SstvModeSpec {
                vis_code: 44,
                width: 320,
                height: 256,
                lines_per_block: 1,
                sync_ms: 4.862,
                porch_ms: 0.572,
                sep_ms: 0.572,
                chan_ms: 146.432,
                chroma_ms: 146.432,
                block_ms: 446.446,
                encoding: SstvColorEncoding::MartinGbr,
            },
            Self::MartinM2 => SstvModeSpec {
                vis_code: 40,
                width: 320,
                height: 256,
                lines_per_block: 1,
                sync_ms: 4.862,
                porch_ms: 0.572,
                sep_ms: 0.572,
                chan_ms: 73.216,
                chroma_ms: 73.216,
                block_ms: 226.798,
                encoding: SstvColorEncoding::MartinGbr,
            },
            Self::ScottieS1 => SstvModeSpec {
                vis_code: 60,
                width: 320,
                height: 256,
                lines_per_block: 1,
                sync_ms: 9.000,
                porch_ms: 1.500,
                sep_ms: 1.500,
                chan_ms: 138.240,
                chroma_ms: 138.240,
                block_ms: 428.220,
                encoding: SstvColorEncoding::ScottieGbr,
            },
            Self::ScottieS2 => SstvModeSpec {
                vis_code: 56,
                width: 320,
                height: 256,
                lines_per_block: 1,
                sync_ms: 9.000,
                porch_ms: 1.500,
                sep_ms: 1.500,
                chan_ms: 88.064,
                chroma_ms: 88.064,
                block_ms: 277.692,
                encoding: SstvColorEncoding::ScottieGbr,
            },
            Self::ScottieDx => SstvModeSpec {
                vis_code: 76,
                width: 320,
                height: 256,
                lines_per_block: 1,
                sync_ms: 9.000,
                porch_ms: 1.500,
                sep_ms: 1.500,
                chan_ms: 345.600,
                chroma_ms: 345.600,
                block_ms: 1050.300,
                encoding: SstvColorEncoding::ScottieGbr,
            },
            Self::Pd50 => SstvModeSpec {
                vis_code: 93,
                width: 320,
                height: 256,
                lines_per_block: 2,
                sync_ms: 20.000,
                porch_ms: 2.080,
                sep_ms: 0.0,
                chan_ms: 91.520,
                chroma_ms: 91.520,
                block_ms: 388.160,
                encoding: SstvColorEncoding::PdYcrcbPair,
            },
            Self::Pd90 => SstvModeSpec {
                vis_code: 99,
                width: 320,
                height: 256,
                lines_per_block: 2,
                sync_ms: 20.000,
                porch_ms: 2.080,
                sep_ms: 0.0,
                chan_ms: 170.240,
                chroma_ms: 170.240,
                block_ms: 703.040,
                encoding: SstvColorEncoding::PdYcrcbPair,
            },
            Self::Pd120 => SstvModeSpec {
                vis_code: 95,
                width: 640,
                height: 496,
                lines_per_block: 2,
                sync_ms: 20.000,
                porch_ms: 2.080,
                sep_ms: 0.0,
                chan_ms: 121.600,
                chroma_ms: 121.600,
                block_ms: 508.480,
                encoding: SstvColorEncoding::PdYcrcbPair,
            },
            Self::Pd160 => SstvModeSpec {
                vis_code: 98,
                width: 512,
                height: 400,
                lines_per_block: 2,
                sync_ms: 20.000,
                porch_ms: 2.080,
                sep_ms: 0.0,
                chan_ms: 195.584,
                chroma_ms: 195.584,
                block_ms: 804.416,
                encoding: SstvColorEncoding::PdYcrcbPair,
            },
            Self::Pd180 => SstvModeSpec {
                vis_code: 96,
                width: 640,
                height: 496,
                lines_per_block: 2,
                sync_ms: 20.000,
                porch_ms: 2.080,
                sep_ms: 0.0,
                chan_ms: 183.040,
                chroma_ms: 183.040,
                block_ms: 754.240,
                encoding: SstvColorEncoding::PdYcrcbPair,
            },
            Self::Pd240 => SstvModeSpec {
                vis_code: 97,
                width: 640,
                height: 496,
                lines_per_block: 2,
                sync_ms: 20.000,
                porch_ms: 2.080,
                sep_ms: 0.0,
                chan_ms: 244.480,
                chroma_ms: 244.480,
                block_ms: 1000.000,
                encoding: SstvColorEncoding::PdYcrcbPair,
            },
            Self::Robot36 => SstvModeSpec {
                vis_code: 8,
                width: 320,
                height: 240,
                lines_per_block: 1,
                sync_ms: 9.000,
                porch_ms: 3.000,
                sep_ms: 6.000, // 4.5 ms 1500/2300 Hz sep + 1.5 ms 1900 Hz porch
                chan_ms: 88.000,
                chroma_ms: 44.000,
                block_ms: 150.000,
                encoding: SstvColorEncoding::Robot36Ycrcb,
            },
            Self::Robot72 => SstvModeSpec {
                vis_code: 12,
                width: 320,
                height: 240,
                lines_per_block: 1,
                sync_ms: 9.000,
                porch_ms: 3.000,
                sep_ms: 6.000, // 4.5 ms + 1.5 ms before each chroma scan
                chan_ms: 138.000,
                chroma_ms: 69.000,
                block_ms: 300.000,
                encoding: SstvColorEncoding::Robot72Ycrcb,
            },
            Self::Robot24Bw => SstvModeSpec {
                vis_code: 10,
                width: 320,
                height: 240,
                lines_per_block: 1,
                sync_ms: 7.000,
                porch_ms: 0.0,
                sep_ms: 0.0,
                chan_ms: 93.000,
                chroma_ms: 0.0,
                block_ms: 100.000,
                encoding: SstvColorEncoding::MonochromeBw,
            },
            Self::WraaseSc2_180 => SstvModeSpec {
                vis_code: 55,
                width: 320,
                height: 256,
                lines_per_block: 1,
                sync_ms: 5.5225,
                porch_ms: 0.500,
                sep_ms: 0.0,
                chan_ms: 235.000,
                chroma_ms: 235.000,
                block_ms: 711.0225,
                encoding: SstvColorEncoding::SequentialRgb,
            },
            Self::PasokonP3 => SstvModeSpec {
                vis_code: 113,
                width: 640,
                height: 496,
                lines_per_block: 1,
                sync_ms: 5.208,
                porch_ms: 1.042,
                sep_ms: 1.042,
                chan_ms: 133.333,
                chroma_ms: 133.333,
                block_ms: 409.375,
                encoding: SstvColorEncoding::SequentialRgb,
            },
        }
    }

    /// Total frame transmission time in seconds (excluding ~1s VIS header).
    pub fn total_frame_secs(self) -> f32 {
        let sp = self.spec();
        let blocks = sp.height / sp.lines_per_block.max(1);
        (blocks as f32 * sp.block_ms) * 0.001
    }

    /// Official verified IARU HF SSTV Calling & ARISS / ISS VHF SSTV frequencies.
    pub fn verified_sstv_presets() -> &'static [(&'static str, u64, DemodMode, f32)] {
        &[
            ("80m", 3_730_000, DemodMode::Lsb, 3_000.0),
            ("40m", 7_171_000, DemodMode::Lsb, 3_000.0),
            ("20m", 14_230_000, DemodMode::Usb, 3_000.0),
            ("20m DX", 14_233_000, DemodMode::Usb, 3_000.0),
            ("15m", 21_340_000, DemodMode::Usb, 3_000.0),
            ("10m", 28_680_000, DemodMode::Usb, 3_000.0),
            ("ISS 2m", 145_800_000, DemodMode::Nfm, 12_500.0),
        ]
    }
}

/// Converts SSTV audio tone frequency (`1500..=2300 Hz`) into normalized pixel intensity `[0.0, 255.0]`.
#[inline]
pub fn freq_to_level255(freq_hz: f32) -> f32 {
    (((freq_hz - 1500.0) / 800.0) * 255.0).clamp(0.0, 255.0)
}

#[inline]
pub fn level255_to_freq(level: f32) -> f32 {
    1500.0 + (level.clamp(0.0, 255.0) / 255.0) * 800.0
}

/// Standard Robot / PD SSTV `Y, R-Y (Cr), B-Y (Cb)` (`0..=255`) -> `sRGB` (`[u8; 3]`).
/// Follows the official JL1EFV / N7CXI SSTV color equation used by MMSSTV & QSSTV.
#[inline]
pub fn sstv_ycrcb_to_rgb(y: f32, ry: f32, by: f32) -> [u8; 3] {
    let y_adj = 1.164 * (y - 16.0);
    let cr = ry - 128.0;
    let cb = by - 128.0;
    let r = (y_adj + 1.596 * cr).round().clamp(0.0, 255.0) as u8;
    let g = (y_adj - 0.813 * cr - 0.391 * cb).round().clamp(0.0, 255.0) as u8;
    let b = (y_adj + 2.018 * cb).round().clamp(0.0, 255.0) as u8;
    [r, g, b]
}

/// Inverse `sRGB` -> SSTV `(Y, R-Y, B-Y)` (`0..=255`) for the SSTV test waveform generator.
#[inline]
pub fn sstv_rgb_to_ycrcb(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    let y = (16.0 + 0.003906 * (65.738 * rf + 129.057 * gf + 25.064 * bf)).clamp(0.0, 255.0);
    let ry = (128.0 + 0.003906 * (112.439 * rf - 94.154 * gf - 18.285 * bf)).clamp(0.0, 255.0);
    let by = (128.0 + 0.003906 * (-37.945 * rf - 74.494 * gf + 112.439 * bf)).clamp(0.0, 255.0);
    (y, ry, by)
}

// ============================================================================
// PURE-RUST ZERO-DEPENDENCY LOSSLESS PNG ENCODER (`IHDR` + `tEXt` + `IDAT` + `IEND`)
// ============================================================================

fn png_crc32(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn push_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    out.extend_from_slice(&png_crc32(chunk_type, data).to_be_bytes());
}

/// Encodes an RGB24 pixel buffer (`width * height * 3` bytes) into a standard compliant,
/// 100% lossless PNG file with embedded SSTV mode/frequency/timestamp `tEXt` metadata.
pub fn encode_rgb24_png(width: usize, height: usize, rgb: &[u8], comment_meta: &str) -> Vec<u8> {
    assert_eq!(rgb.len(), width * height * 3);

    // Build raw PNG scanlines (`filter_byte = 0x00` + `width * 3` RGB bytes per row)
    let row_len = 1 + width * 3;
    let mut raw_scanlines = Vec::with_capacity(height * row_len);
    for y in 0..height {
        raw_scanlines.push(0x00); // Filter method 0: None
        let start = y * width * 3;
        raw_scanlines.extend_from_slice(&rgb[start..start + width * 3]);
    }

    // Wrap in RFC 1950 zlib stream using 65 535-byte stored RFC 1951 deflate blocks + Adler-32
    let mut zlib = Vec::with_capacity(raw_scanlines.len() + (raw_scanlines.len() / 65_535 + 2) * 5 + 8);
    zlib.push(0x78); // CMF: Deflate, 32K window
    zlib.push(0x01); // FLG: FCHECK valid ((0x7801 % 31) == 0)

    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in &raw_scanlines {
        s1 = (s1 + (b as u32)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    let adler32 = (s2 << 16) | s1;

    let chunks: Vec<&[u8]> = if raw_scanlines.is_empty() {
        vec![&[]]
    } else {
        raw_scanlines.chunks(65_535).collect()
    };
    for (idx, blk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        zlib.push(if is_last { 0x01 } else { 0x00 }); // BFINAL + BTYPE=00 (stored)
        let len = blk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(blk);
    }
    zlib.extend_from_slice(&adler32.to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 256);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    // 1. IHDR (width, height, bit_depth=8, color_type=2 RGB24, compression=0, filter=0, interlace=0)
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&(width as u32).to_be_bytes());
    ihdr[4..8].copy_from_slice(&(height as u32).to_be_bytes());
    ihdr[8] = 8; // 8 bits/channel
    ihdr[9] = 2; // Truecolor RGB
    push_png_chunk(&mut png, b"IHDR", &ihdr);

    // 2. tEXt metadata chunks (Latin-1 safe printable ASCII)
    let mut sw_txt = b"Software\0TekkSDR Pure-Rust WebAssembly SSTV Decoder".to_vec();
    push_png_chunk(&mut png, b"tEXt", &sw_txt);
    sw_txt.clear();
    if !comment_meta.is_empty() {
        let mut cmt = b"Comment\0".to_vec();
        for ch in comment_meta.bytes() {
            cmt.push(if (0x20..=0x7E).contains(&ch) { ch } else { b' ' });
        }
        push_png_chunk(&mut png, b"tEXt", &cmt);
    }

    // 3. IDAT
    push_png_chunk(&mut png, b"IDAT", &zlib);

    // 4. IEND
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

// ============================================================================
// PROCEDURAL `OM7TEK` SSTV TEST CARD & 12 000 Hz WAVEFORM SYNTHESIZER
// ============================================================================

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' | '8' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' | '1' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' | '0' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' | '5' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b10010, 0b10010, 0b10010, 0b11111, 0b00010, 0b00010, 0b00010],
        '6' => [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        _ => [0; 7],
    }
}

fn stamp_text_rgb(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    scale: usize,
    text: &str,
    fg: [u8; 3],
) {
    let mut cx = x0;
    for ch in text.chars() {
        let g = glyph_5x7(ch);
        for (ry, &row_bits) in g.iter().enumerate() {
            for rx in 0..5 {
                if ((row_bits >> (4 - rx)) & 1) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = cx + rx * scale + sx;
                            let py = y0 + ry * scale + sy;
                            if px < w && py < h {
                                let idx = (py * w + px) * 3;
                                rgb[idx..idx + 3].copy_from_slice(&fg);
                            }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

/// Renders an authentic amateur radio **SMPTE Color-Bar + Grayscale + Callsign (`OM7TEK JN98`)** SSTV test card.
pub fn render_test_card_rgb(width: usize, height: usize, mode: SstvMode) -> Vec<u8> {
    const BARS: [[u8; 3]; 8] = [
        [235, 235, 235], // White
        [235, 220, 28],  // Yellow
        [28, 220, 235],  // Cyan
        [36, 215, 64],   // Green
        [225, 42, 215],  // Magenta
        [228, 42, 42],   // Red
        [38, 68, 235],   // Blue
        [20, 22, 26],    // Black
    ];

    let mut rgb = vec![0u8; width * height * 3];
    let top_banner_h = height / 5;
    let bars_end_y = (height * 3) / 4;

    for y in 0..height {
        for x in 0..width {
            let px = if y < top_banner_h {
                // Dark navy header with slant-check vertical white border markers
                if x < 6 || x + 6 >= width || y < 3 || y + 2 >= top_banner_h {
                    [245, 190, 65]
                } else {
                    [16, 24, 36]
                }
            } else if y < bars_end_y {
                let bi = (x * BARS.len()) / width;
                BARS[bi.min(7)]
            } else {
                // Bottom grayscale ramp for linearity & black/white level check
                let luma = ((x * 255) / width.saturating_sub(1).max(1)) as u8;
                [luma, luma, luma]
            };
            let idx = (y * width + x) * 3;
            rgb[idx..idx + 3].copy_from_slice(&px);
        }
    }

    let sc = (width / 160).max(2);
    stamp_text_rgb(
        &mut rgb,
        width,
        height,
        12 * sc / 2,
        (top_banner_h.saturating_sub(7 * sc)) / 2,
        sc,
        &format!("CQ SSTV OM7TEK {}", mode.badge()),
        [248, 250, 252],
    );
    rgb
}

struct ToneEmitter {
    samples: Vec<f32>,
    phase: f32,
    rem_samples: f32,
    freq_offset_hz: f32,
}

impl ToneEmitter {
    fn new(cap: usize, freq_offset_hz: f32) -> Self {
        Self {
            samples: Vec::with_capacity(cap),
            phase: 0.0,
            rem_samples: 0.0,
            freq_offset_hz,
        }
    }

    fn emit_ms(&mut self, freq_hz: f32, duration_ms: f32) {
        let exact = duration_ms * 0.001 * SSTV_SR + self.rem_samples;
        let count = exact.floor() as usize;
        self.rem_samples = exact - (count as f32);
        let dphi = TAU * (freq_hz + self.freq_offset_hz) / SSTV_SR;
        for _ in 0..count {
            self.samples.push(0.65 * self.phase.sin());
            self.phase += dphi;
            if self.phase >= TAU {
                self.phase -= TAU;
            }
        }
    }

    fn emit_scan_channel(&mut self, values: &[f32], duration_ms: f32) {
        let exact = duration_ms * 0.001 * SSTV_SR + self.rem_samples;
        let count = exact.floor() as usize;
        self.rem_samples = exact - (count as f32);
        let w = values.len().max(1);
        for i in 0..count {
            let col = ((i * w) / count.max(1)).min(w - 1);
            let f = level255_to_freq(values[col]) + self.freq_offset_hz;
            self.samples.push(0.65 * self.phase.sin());
            self.phase += TAU * f / SSTV_SR;
            if self.phase >= TAU {
                self.phase -= TAU;
            }
        }
    }
}

/// Synthesizes a complete `12 000 Hz` SSTV transmission (optional VIS calibration header + scanlines
/// up to `max_lines` so tests and live demos can synthesize either a full frame or fast preview).
pub fn synthesize_sstv_audio_12k(
    mode: SstvMode,
    rgb: &[u8],
    include_vis: bool,
    freq_offset_hz: f32,
    max_lines: Option<usize>,
) -> Vec<f32> {
    let sp = mode.spec();
    let lines = max_lines.unwrap_or(sp.height).min(sp.height);
    let est_samples = ((lines as f32 / sp.lines_per_block as f32) * sp.block_ms * 12.0) as usize + 16_000;
    let mut em = ToneEmitter::new(est_samples, freq_offset_hz);

    // Leading quiet guard
    em.emit_ms(1750.0, 12.0);

    if include_vis {
        // Standard SSTV Calibration Leader + Break + Leader + 8-bit VIS (7 data LSB-first + even parity)
        em.emit_ms(1900.0, 300.0);
        em.emit_ms(1200.0, 10.0);
        em.emit_ms(1900.0, 300.0);
        em.emit_ms(1200.0, 30.0); // VIS start bit
        let vis7 = sp.vis_code & 0x7F;
        let mut ones = 0u32;
        for b in 0..7 {
            let bit = (vis7 >> b) & 1;
            ones += bit as u32;
            em.emit_ms(if bit != 0 { 1100.0 } else { 1300.0 }, 30.0);
        }
        let parity = (ones & 1) as u8; // Even parity
        em.emit_ms(if parity != 0 { 1100.0 } else { 1300.0 }, 30.0);
        em.emit_ms(1200.0, 30.0); // VIS stop bit
    }

    let w = sp.width;
    let mut ch_a = vec![0.0f32; w];
    let mut ch_b = vec![0.0f32; w];
    let mut ch_c = vec![0.0f32; w];
    let mut ch_d = vec![0.0f32; w];

    match sp.encoding {
        SstvColorEncoding::MartinGbr => {
            for y in 0..lines {
                for x in 0..w {
                    let i = (y * w + x) * 3;
                    ch_a[x] = rgb[i + 1] as f32; // Green
                    ch_b[x] = rgb[i + 2] as f32; // Blue
                    ch_c[x] = rgb[i] as f32;     // Red
                }
                em.emit_ms(1200.0, sp.sync_ms);
                em.emit_ms(1500.0, sp.porch_ms);
                em.emit_scan_channel(&ch_a, sp.chan_ms);
                em.emit_ms(1500.0, sp.sep_ms);
                em.emit_scan_channel(&ch_b, sp.chan_ms);
                em.emit_ms(1500.0, sp.sep_ms);
                em.emit_scan_channel(&ch_c, sp.chan_ms);
                em.emit_ms(1500.0, sp.sep_ms);
            }
        }
        SstvColorEncoding::ScottieGbr => {
            // Initial 9.0 ms Scottie starting sync pulse before line 0
            em.emit_ms(1200.0, sp.sync_ms);
            for y in 0..lines {
                for x in 0..w {
                    let i = (y * w + x) * 3;
                    ch_a[x] = rgb[i + 1] as f32; // Green
                    ch_b[x] = rgb[i + 2] as f32; // Blue
                    ch_c[x] = rgb[i] as f32;     // Red
                }
                em.emit_ms(1500.0, sp.sep_ms);
                em.emit_scan_channel(&ch_a, sp.chan_ms);
                em.emit_ms(1500.0, sp.sep_ms);
                em.emit_scan_channel(&ch_b, sp.chan_ms);
                em.emit_ms(1200.0, sp.sync_ms);
                em.emit_ms(1500.0, sp.porch_ms);
                em.emit_scan_channel(&ch_c, sp.chan_ms);
            }
        }
        SstvColorEncoding::SequentialRgb => {
            for y in 0..lines {
                for x in 0..w {
                    let i = (y * w + x) * 3;
                    ch_a[x] = rgb[i] as f32;     // Red
                    ch_b[x] = rgb[i + 1] as f32; // Green
                    ch_c[x] = rgb[i + 2] as f32; // Blue
                }
                em.emit_ms(1200.0, sp.sync_ms);
                em.emit_ms(1500.0, sp.porch_ms);
                em.emit_scan_channel(&ch_a, sp.chan_ms);
                if sp.sep_ms > 0.0 {
                    em.emit_ms(1500.0, sp.sep_ms);
                }
                em.emit_scan_channel(&ch_b, sp.chan_ms);
                if sp.sep_ms > 0.0 {
                    em.emit_ms(1500.0, sp.sep_ms);
                }
                em.emit_scan_channel(&ch_c, sp.chan_ms);
                if mode == SstvMode::PasokonP3 {
                    em.emit_ms(1500.0, sp.porch_ms);
                }
            }
        }
        SstvColorEncoding::PdYcrcbPair => {
            let pairs = lines / 2;
            for p in 0..pairs {
                let y0 = p * 2;
                let y1 = y0 + 1;
                for x in 0..w {
                    let i0 = (y0 * w + x) * 3;
                    let i1 = (y1 * w + x) * 3;
                    let (yv0, ry0, by0) = sstv_rgb_to_ycrcb(rgb[i0], rgb[i0 + 1], rgb[i0 + 2]);
                    let (yv1, ry1, by1) = sstv_rgb_to_ycrcb(rgb[i1], rgb[i1 + 1], rgb[i1 + 2]);
                    ch_a[x] = yv0;
                    ch_b[x] = 0.5 * (ry0 + ry1);
                    ch_c[x] = 0.5 * (by0 + by1);
                    ch_d[x] = yv1;
                }
                em.emit_ms(1200.0, sp.sync_ms);
                em.emit_ms(1500.0, sp.porch_ms);
                em.emit_scan_channel(&ch_a, sp.chan_ms);
                em.emit_scan_channel(&ch_b, sp.chan_ms);
                em.emit_scan_channel(&ch_c, sp.chan_ms);
                em.emit_scan_channel(&ch_d, sp.chan_ms);
            }
        }
        SstvColorEncoding::Robot36Ycrcb => {
            for y in 0..lines {
                let is_odd = (y & 1) != 0;
                for x in 0..w {
                    let i = (y * w + x) * 3;
                    let (yv, ry, by) = sstv_rgb_to_ycrcb(rgb[i], rgb[i + 1], rgb[i + 2]);
                    ch_a[x] = yv;
                    ch_b[x] = if is_odd { by } else { ry };
                }
                em.emit_ms(1200.0, sp.sync_ms);
                em.emit_ms(1500.0, sp.porch_ms);
                em.emit_scan_channel(&ch_a, sp.chan_ms);
                em.emit_ms(if is_odd { 2300.0 } else { 1500.0 }, 4.5);
                em.emit_ms(1900.0, 1.5);
                em.emit_scan_channel(&ch_b, sp.chroma_ms);
            }
        }
        SstvColorEncoding::Robot72Ycrcb => {
            for y in 0..lines {
                for x in 0..w {
                    let i = (y * w + x) * 3;
                    let (yv, ry, by) = sstv_rgb_to_ycrcb(rgb[i], rgb[i + 1], rgb[i + 2]);
                    ch_a[x] = yv;
                    ch_b[x] = ry;
                    ch_c[x] = by;
                }
                em.emit_ms(1200.0, sp.sync_ms);
                em.emit_ms(1500.0, sp.porch_ms);
                em.emit_scan_channel(&ch_a, sp.chan_ms);
                em.emit_ms(1500.0, 4.5);
                em.emit_ms(1900.0, 1.5);
                em.emit_scan_channel(&ch_b, sp.chroma_ms);
                em.emit_ms(2300.0, 4.5);
                em.emit_ms(1900.0, 1.5);
                em.emit_scan_channel(&ch_c, sp.chroma_ms);
            }
        }
        SstvColorEncoding::MonochromeBw => {
            for y in 0..lines {
                for x in 0..w {
                    let i = (y * w + x) * 3;
                    let (yv, _, _) = sstv_rgb_to_ycrcb(rgb[i], rgb[i + 1], rgb[i + 2]);
                    ch_a[x] = yv;
                }
                em.emit_ms(1200.0, sp.sync_ms);
                em.emit_scan_channel(&ch_a, sp.chan_ms);
            }
        }
    }

    // Trailing guard flushes the 31-tap FIR discriminator group delay (~1.25 ms) on the final scanline
    em.emit_ms(1750.0, 12.0);

    em.samples
}
