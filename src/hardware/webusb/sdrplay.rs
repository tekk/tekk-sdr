//! User-space WebUSB driver for the **SDRplay RSP family** (`RSP1`, `RSP1A`, `RSP1B`,
//! `RSP2 / RSP2pro`, `RSPduo`, `RSPdx`, `RSPdx-R2`) and **Mirics MSi2500 + MSi001**
//! software-defined radios (`MSI.SDR` panadapters and MSi2500 OEM sticks).
//!
//! Implements the open-source `libmirisdr-5` / Linux `msi2500.c` low-level USB register protocol:
//! - Device-recipient (`0x40`) vendor control transfers (`CMD_WREG = 0x41`,
//!   `CMD_START_STREAMING = 0x43`, `CMD_STOP_STREAMING = 0x45`), avoiding `CMD_WGPIO = 0x49`
//!   which stalls/NAKs EP0 indefinitely on `RSP1A` (`1df7:3000`) and controlling GPIO bits
//!   via `MSi2500` `reg 0x08` instead.
//! - Complete `MSi001` fractional-N RF synthesizer (`10 kHz` – `2.0 GHz`, including `< 50 MHz`
//!   +120 MHz AM upconverter path, VHF, Band III, Band IV/V, and L-Band).
//! - All four `MSi2500` 1024-byte framed packet unpackers (`252_S16` 14-bit, `336_S16` 12-bit,
//!   `384_S16` 10+2-bit floating exponent, and `504_S16` 8-bit).
//! - Supports both **Bulk IN (`Alt 3`)** and **Isochronous IN (`Alt 1`)** USB streaming.

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 7671, "productId": 9472},
    {"vendorId": 7671, "productId": 12288},
    {"vendorId": 7671, "productId": 12304},
    {"vendorId": 7671, "productId": 12320},
    {"vendorId": 7671, "productId": 12336},
    {"vendorId": 7671, "productId": 12368},
    {"vendorId": 7671, "productId": 12384},
    {"vendorId": 8256, "productId": 54016},
    {"vendorId": 1994, "productId": 34193},
    {"vendorId": 1211, "productId": 1335},
    {"vendorId": 1297, "productId": 55}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (2_000_000, "2.00 MS/s (14-bit 252)"),
    (3_000_000, "3.00 MS/s (14-bit 252)"),
    (4_000_000, "4.00 MS/s (14-bit 252)"),
    (6_000_000, "6.00 MS/s (14-bit 252)"),
    (8_000_000, "8.00 MS/s (12-bit 336)"),
    (9_000_000, "9.00 MS/s (10+2b 384)"),
    (10_000_000, "10.00 MS/s (8-bit 504)"),
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    matches!(
        (vid, pid),
        (0x1df7, 0x2500) // SDRplay RSP1 / Mirics MSi2500 / MSI.SDR
            | (0x1df7, 0x3000) // SDRplay RSP1A
            | (0x1df7, 0x3010) // SDRplay RSP2 / RSP2pro
            | (0x1df7, 0x3020) // SDRplay RSPduo
            | (0x1df7, 0x3030) // SDRplay RSPdx
            | (0x1df7, 0x3050) // SDRplay RSP1B
            | (0x1df7, 0x3060) // SDRplay RSPdx-R2
            | (0x2040, 0xd300) // Hauppauge MSi2500
            | (0x07ca, 0x8591) // AverMedia MSi2500
            | (0x04bb, 0x0537) // IO-DATA MSi2500
            | (0x0511, 0x0037) // Logitec MSi2500
    )
}

pub fn variant_name(vid: u16, pid: u16) -> &'static str {
    match (vid, pid) {
        (0x1df7, 0x2500) => "SDRplay RSP1 / MSi2500",
        (0x1df7, 0x3000) => "SDRplay RSP1A",
        (0x1df7, 0x3010) => "SDRplay RSP2 / RSP2pro",
        (0x1df7, 0x3020) => "SDRplay RSPduo",
        (0x1df7, 0x3030) => "SDRplay RSPdx",
        (0x1df7, 0x3050) => "SDRplay RSP1B",
        (0x1df7, 0x3060) => "SDRplay RSPdx-R2",
        _ => "Mirics MSi2500 SDR",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiriPacketFormat {
    Fmt252S16, // 14-bit: 252 I/Q pairs per 1024-byte frame (<= 6.048 MS/s)
    Fmt336S16, // 12-bit: 336 I/Q pairs per 1024-byte frame (<= 8.064 MS/s)
    Fmt384S16, // 10+2-bit: 384 I/Q pairs per 1024-byte frame (<= 9.216 MS/s)
    Fmt504S16, // 8-bit: 504 I/Q pairs per 1024-byte frame (> 9.216 MS/s)
}

impl MiriPacketFormat {
    pub fn for_sample_rate(rate_hz: u32) -> Self {
        if rate_hz <= 6_048_000 {
            Self::Fmt252S16
        } else if rate_hz <= 8_064_000 {
            Self::Fmt336S16
        } else if rate_hz <= 9_216_000 {
            Self::Fmt384S16
        } else {
            Self::Fmt504S16
        }
    }
}

/// Detects a 512-byte USB Bulk half-frame misalignment on `MSi2500` 1024-byte packets
/// by checking whether consecutive 1024-byte headers increment their `u32` LE sample counter
/// at byte offset `512` instead of byte offset `0`.
pub fn detect_msi2500_512_shift(bytes: &[u8]) -> bool {
    if bytes.len() < 2560 {
        return false;
    }
    let has_valid_headers = |off: usize| -> bool {
        let a0 = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        let a1 = u32::from_le_bytes([
            bytes[off + 1024],
            bytes[off + 1025],
            bytes[off + 1026],
            bytes[off + 1027],
        ]);
        let a2 = u32::from_le_bytes([
            bytes[off + 2048],
            bytes[off + 2049],
            bytes[off + 2050],
            bytes[off + 2051],
        ]);
        let d0 = a1.wrapping_sub(a0);
        let d1 = a2.wrapping_sub(a1);
        (120..=1024).contains(&d0) && d0 == d1
    };
    !has_valid_headers(0) && has_valid_headers(512)
}

/// Unpacks 1024-byte `MSi2500` USB packets (16-byte sequence header + 1008-byte sample body)
/// into normalized `Complex32` I/Q samples across all four hardware bit-packing modes.
pub fn unpack_msi2500_packets(bytes: &[u8], fmt: MiriPacketFormat, out: &mut Vec<Complex32>) {
    let blocks = bytes.len() / 1024;
    out.clear();
    if blocks == 0 {
        return;
    }
    let scale = 1.0 / 32768.0f32;

    match fmt {
        MiriPacketFormat::Fmt252S16 => {
            out.reserve(blocks * 252);
            for blk in bytes.chunks_exact(1024) {
                let body = &blk[16..1024];
                for q in body.chunks_exact(4) {
                    let i16_i = (((q[0] as u16) << 2) | ((q[1] as u16) << 10)) as i16;
                    let i16_q = (((q[2] as u16) << 2) | ((q[3] as u16) << 10)) as i16;
                    out.push(Complex32::new(i16_i as f32 * scale, i16_q as f32 * scale));
                }
            }
        }
        MiriPacketFormat::Fmt336S16 => {
            out.reserve(blocks * 336);
            for blk in bytes.chunks_exact(1024) {
                let body = &blk[16..1024];
                for t in body.chunks_exact(3) {
                    let i16_i = (((t[0] as u16) << 4) | (((t[1] & 0x0f) as u16) << 12)) as i16;
                    let i16_q = (((t[1] & 0xf0) as u16) | ((t[2] as u16) << 8)) as i16;
                    out.push(Complex32::new(i16_i as f32 * scale, i16_q as f32 * scale));
                }
            }
        }
        MiriPacketFormat::Fmt384S16 => {
            out.reserve(blocks * 384);
            for blk in bytes.chunks_exact(1024) {
                // 16B header + 6 * 164B sub-blocks (160B data + 4B exponent shift) + 24B trailer
                let sub_area = &blk[16..1000];
                for sub in sub_area.chunks_exact(164) {
                    let shift = u32::from_le_bytes([sub[160], sub[161], sub[162], sub[163]]);
                    for (k, s) in sub[0..160].chunks_exact(10).enumerate() {
                        let mut d = [
                            (((s[0] as u16) << 6) | (((s[1] & 0x03) as u16) << 14)) as i16,
                            ((((s[1] & 0xfc) as u16) << 4) | (((s[2] & 0x0f) as u16) << 12)) as i16,
                            ((((s[2] & 0xf0) as u16) << 2) | (((s[3] & 0x3f) as u16) << 10)) as i16,
                            (((s[3] & 0xc0) as u16) | ((s[4] as u16) << 8)) as i16,
                            (((s[5] as u16) << 6) | (((s[6] & 0x03) as u16) << 14)) as i16,
                            ((((s[6] & 0xfc) as u16) << 4) | (((s[7] & 0x0f) as u16) << 12)) as i16,
                            ((((s[7] & 0xf0) as u16) << 2) | (((s[8] & 0x3f) as u16) << 10)) as i16,
                            (((s[8] & 0xc0) as u16) | ((s[9] as u16) << 8)) as i16,
                        ];
                        let rshift = match (shift >> (2 * k)) & 0x03 {
                            0 => 2,
                            1 => 1,
                            _ => 0,
                        };
                        if rshift > 0 {
                            for v in &mut d {
                                *v >>= rshift;
                            }
                        }
                        for p in d.chunks_exact(2) {
                            out.push(Complex32::new(p[0] as f32 * scale, p[1] as f32 * scale));
                        }
                    }
                }
            }
        }
        MiriPacketFormat::Fmt504S16 => {
            out.reserve(blocks * 504);
            let s8 = 1.0 / 128.0f32;
            for blk in bytes.chunks_exact(1024) {
                let body = &blk[16..1024];
                for pair in body.chunks_exact(2) {
                    let i = (pair[0] as i8 as f32) * s8;
                    let q = (pair[1] as i8 as f32) * s8;
                    out.push(Complex32::new(i, q));
                }
            }
        }
    }
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while a != 0 {
        let c = a;
        a = b % a;
        b = c;
    }
    b.max(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiriBand {
    Am1,
    Am2,
    Vhf,
    Band3,
    Band45,
    LBand,
}

/// Computes the exact `MSi001` tuner register words `(band, reg8_band_sel, reg0, reg5, reg2, reg3_afc, regd)`
/// for a target center frequency (`freq_hz`), sample-rate bandwidth, and antenna port (`0 = Ant A`, `1 = Ant B`, `2 = Hi-Z`).
pub fn compute_msi001_tuning_regs(
    freq_hz: u64,
    sample_rate_hz: u32,
    sdrplay_flavour: bool,
    antenna_port: u8,
) -> (MiriBand, u32, u32, u32, u32, u32, u32) {
    // (low_cut_mhz, mode, upconvert, am_port, lo_div, band_select_word)
    const PLAN_SDRPLAY: &[(u64, u32, u32, u32, u64, u32)] = &[
        (0, 0x01, 1, 2, 16, 0xf580),
        (12, 0x01, 1, 2, 16, 0xf580),
        (30, 0x01, 1, 2, 16, 0xf580),
        (50, 0x02, 0, 0, 32, 0xf180),
        (112, 0x03, 0, 0, 16, 0xf580),
        (250, 0x03, 0, 0, 16, 0xf480),
        (261, 0x06, 0, 0, 8, 0xf480),
        (404, 0x04, 0, 0, 4, 0xf580),
        (1000, 0x05, 0, 0, 2, 0xf580),
    ];
    const PLAN_DEFAULT: &[(u64, u32, u32, u32, u64, u32)] = &[
        (0, 0x01, 1, 2, 16, 0xf780),
        (12, 0x01, 1, 2, 16, 0xff80),
        (30, 0x01, 1, 2, 16, 0xf280),
        (50, 0x02, 0, 0, 32, 0xf380),
        (108, 0x03, 0, 0, 16, 0xfa80),
        (250, 0x03, 0, 0, 16, 0xf680),
        (259, 0x06, 0, 0, 8, 0xf680),
        (330, 0x04, 0, 0, 4, 0xf380),
        (960, 0x05, 0, 0, 2, 0xfa80),
    ];

    let f = freq_hz.clamp(10_000, 2_000_000_000);
    let plan = if sdrplay_flavour {
        PLAN_SDRPLAY
    } else {
        PLAN_DEFAULT
    };
    let mut chosen = plan[0];
    for &row in plan {
        if f >= row.0 * 1_000_000 {
            chosen = row;
        } else {
            break;
        }
    }

    let (_, mode, upconvert, default_am_port, lo_div, mut reg8) = chosen;
    let mut reg0: u32 = 0;
    let mut regd: u32 = 0x0d;
    let mut offset: u64 = 0;

    // RSP2 / RSPduo / RSPdx antenna switch hint in reg8 + AM Hi-Z port selection
    let am_port = if antenna_port == 2 { 0 } else { default_am_port };
    if antenna_port == 1 {
        reg8 ^= 0x0100;
    }

    let band = if mode == 0x01 {
        reg0 |= 0x01 << 4;
        reg0 |= upconvert << 9;
        reg0 |= am_port << 11;
        if upconvert != 0 {
            offset = 120_000_000;
        }
        if am_port == 0 {
            MiriBand::Am1
        } else {
            MiriBand::Am2
        }
    } else {
        reg0 |= mode << 4;
        match mode {
            0x02 => MiriBand::Vhf,
            0x03 | 0x06 => MiriBand::Band3,
            0x04 => MiriBand::Band45,
            _ => MiriBand::LBand,
        }
    };

    // RF synthesizer ON (bit 10), Zero-IF (0 << 12), 24 MHz XTAL (0x02 << 17), normal power modes
    reg0 |= 1 << 10;
    let bw_code: u32 = if sample_rate_hz <= 300_000 {
        0x01
    } else if sample_rate_hz <= 600_000 {
        0x02
    } else if sample_rate_hz <= 1_600_000 {
        0x03
    } else if sample_rate_hz <= 5_000_000 {
        0x04
    } else if sample_rate_hz <= 6_000_000 {
        0x05
    } else if sample_rate_hz <= 7_000_000 {
        0x06
    } else {
        regd |= 1 << 4;
        0x07
    };
    reg0 |= bw_code << 14;
    reg0 |= 0x02 << 17;

    let fvco = (f + offset) * lo_div;
    let n = fvco / 96_000_000;
    let mut thresh = 96_000_000 / lo_div;
    let mut frac = (fvco % 96_000_000) / lo_div;

    let g = gcd_u64(frac, thresh);
    thresh /= g;
    frac /= g;

    let scale_div = (thresh + 4094) / 4095;
    if scale_div > 1 {
        thresh = (thresh + scale_div / 2) / scale_div;
        frac = (frac + scale_div / 2) / scale_div;
    }
    thresh = thresh.max(1);

    let rfvco1 = (96_000_000u128 * ((n * thresh * 4096 + frac * 4096) as u128))
        / ((thresh * 4096 * lo_div) as u128);
    if (f + offset) < rfvco1 as u64 && frac > 0 {
        frac -= 1;
    }
    let rfvco2 = (96_000_000u128 * ((n * thresh * 4096 + frac * 4096) as u128))
        / ((thresh * 4096 * lo_div) as u128);
    let afc = (((f + offset).saturating_sub(rfvco2 as u64) as u128)
        * ((thresh * 4096 * lo_div) as u128)
        / 96_000_000u128) as u32;

    let reg3 = 0x03 | ((afc & 0xfff) << 4);
    let reg5 = 0x05 | (((thresh as u32) & 0xfff) << 4) | (0x28 << 16);
    let reg2 = 0x02 | (((frac as u32) & 0xfff) << 4) | (((n as u32) & 0x3f) << 16);

    (band, reg8, reg0, reg5, reg2, reg3, regd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_msi2500_252_and_336_frames() {
        let mut frame = vec![0u8; 1024];
        // First I/Q pair in 252_S16 after 16-byte header
        frame[16] = 0x10;
        frame[17] = 0x04;
        frame[18] = 0x20;
        frame[19] = 0xfc;

        let mut iq = Vec::new();
        unpack_msi2500_packets(&frame, MiriPacketFormat::Fmt252S16, &mut iq);
        assert_eq!(iq.len(), 252);
        assert!(iq[0].re > 0.0 && iq[0].im < 0.0);

        unpack_msi2500_packets(&frame, MiriPacketFormat::Fmt336S16, &mut iq);
        assert_eq!(iq.len(), 336);

        // Verify 512-byte Bulk half-packet shift detection
        let mut stream = vec![0x55u8; 512]; // 512-byte half-frame garbage prefix
        for k in 0..3u32 {
            let mut blk = vec![0u8; 1024];
            blk[0..4].copy_from_slice(&(1000 + k * 252).to_le_bytes());
            stream.extend_from_slice(&blk);
        }
        assert!(detect_msi2500_512_shift(&stream));
        assert!(!detect_msi2500_512_shift(&stream[512..]));
    }

    #[test]
    fn msi001_synthesizer_handles_hf_upconvert_and_vhf_uhf() {
        let (band_hf, _, reg0_hf, _, _, _, _) =
            compute_msi001_tuning_regs(7_074_000, 2_000_000, true, 0);
        assert_eq!(band_hf, MiriBand::Am2);
        assert_ne!(reg0_hf & (1 << 9), 0, "HF < 50 MHz enables +120 MHz upconverter");

        let (band_fm, _, _, _, reg2_fm, _, _) =
            compute_msi001_tuning_regs(98_700_000, 2_000_000, true, 0);
        assert_eq!(band_fm, MiriBand::Vhf);
        assert_ne!(reg2_fm >> 16, 0);
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use super::{compute_msi001_tuning_regs, variant_name, MiriBand, MiriPacketFormat};
    use crate::hardware::webusb::io;

    const CMD_WREG: u8 = 0x41;
    const CMD_START_STREAMING: u8 = 0x43;
    const CMD_STOP_STREAMING: u8 = 0x45;

    pub struct SdrplayUsb {
        pub dev_id: u32,
        pub model_name: &'static str,
        pub sdrplay_flavour: bool,
        pub prefer_isoc: bool,
        pub use_isoc: bool,
        pub bulk_in_ep: u8,
        pub isoc_in_ep: u8,
        pub isoc_packet_size: u32,
        pub format: MiriPacketFormat,
        pub band: MiriBand,
        pub reg8: u32,
        pub sample_rate_hz: u32,
    }

    impl SdrplayUsb {
        pub async fn open(dev_id: u32, vid: u16, pid: u16, prefer_isoc: bool) -> Result<Self, String> {
            // Claim interface 0 at Alt 0 during register initialization (matches libmirisdr-5 mirisdr_setup)
            let _ = io::open_and_claim(dev_id, 1, 0, 0).await?;

            let s = Self {
                dev_id,
                model_name: variant_name(vid, pid),
                sdrplay_flavour: vid == 0x1df7 && pid >= 0x2500,
                prefer_isoc,
                use_isoc: prefer_isoc,
                bulk_in_ep: 1,
                isoc_in_ep: 1,
                isoc_packet_size: 3072,
                format: MiriPacketFormat::Fmt252S16,
                band: MiriBand::Vhf,
                reg8: 0xf580,
                sample_rate_hz: 2_000_000,
            };

            // Stop any previous streaming session before ADC init
            let _ = s.ctrl_out(CMD_STOP_STREAMING, 0, 0).await;
            let _ = s.write_reg(0x03, 0x010000).await;
            s.adc_init().await?;
            Ok(s)
        }

        /// Selects the streaming USB alternate setting (`Alt 1` Isochronous or `Alt 3` Bulk on `EP 0x81`)
        /// right before queueing URBs and issuing `CMD_START_STREAMING` (matches `mirisdr_read_async`).
        pub async fn select_streaming_alt(&mut self) -> Result<(), String> {
            let first_alt = if self.prefer_isoc { -3 } else { -2 };
            let second_alt = if self.prefer_isoc { -2 } else { -3 };

            let claimed = match io::open_and_claim(self.dev_id, 1, 0, first_alt).await {
                Ok(c)
                    if (self.prefer_isoc && c.isoc_in_ep > 0)
                        || (!self.prefer_isoc && c.bulk_in_ep > 0) =>
                {
                    c
                }
                _ => io::open_and_claim(self.dev_id, 1, 0, second_alt).await?,
            };

            self.use_isoc = if self.prefer_isoc {
                claimed.isoc_in_ep > 0
            } else {
                claimed.bulk_in_ep == 0 && claimed.isoc_in_ep > 0
            };
            if claimed.bulk_in_ep > 0 {
                self.bulk_in_ep = claimed.bulk_in_ep;
            }
            if claimed.isoc_in_ep > 0 {
                self.isoc_in_ep = claimed.isoc_in_ep;
            }
            if claimed.isoc_packet_size > 0 {
                self.isoc_packet_size = claimed.isoc_packet_size.max(3072);
            }
            Ok(())
        }

        async fn ctrl_out(&self, cmd: u8, w_value: u16, w_index: u16) -> Result<(), String> {
            // Linux kernel `msi2500.c` uses device recipient (`0x40`), verified directly on
            // `SDRplay RSP1A (1df7:3000)` and permitted by WebUSB for all 16-bit `wIndex` values.
            match io::vendor_out(self.dev_id, cmd, w_value, w_index, &[]).await {
                Ok(()) => Ok(()),
                Err(e) if w_index == 0 => {
                    io::vendor_ep_out(self.dev_id, cmd, w_value, 0, &[])
                        .await
                        .or(Err(e))
                }
                Err(e) => Err(e),
            }
        }

        pub async fn write_reg(&self, reg: u8, val: u32) -> Result<(), String> {
            let w_value = (((val & 0xff) as u16) << 8) | (reg as u16);
            let w_index = ((val >> 8) & 0xffff) as u16;
            self.ctrl_out(CMD_WREG, w_value, w_index).await
        }

        async fn adc_init(&self) -> Result<(), String> {
            self.write_reg(0x08, 0x006080).await?;
            self.write_reg(0x05, 0x00000c).await?;
            self.write_reg(0x00, 0x000200).await?;
            self.write_reg(0x02, 0x004801).await?;
            self.write_reg(0x08, 0x00f380).await
        }

        pub async fn set_sample_rate(&mut self, rate_hz: u32) -> Result<(), String> {
            let rate = rate_hz.clamp(1_300_000, 10_500_000);
            self.sample_rate_hz = rate;
            self.format = MiriPacketFormat::for_sample_rate(rate);

            let reg7 = match self.format {
                MiriPacketFormat::Fmt252S16 => 0x000094,
                MiriPacketFormat::Fmt336S16 => 0x000085,
                MiriPacketFormat::Fmt384S16 => 0x0000a5,
                MiriPacketFormat::Fmt504S16 => 0x000c94,
            };
            self.write_reg(0x07, reg7).await?;

            let mut div_i: u64 = 4;
            let mut vco: u64 = (rate as u64) * div_i * 12;
            while div_i < 16 {
                vco = (rate as u64) * div_i * 12;
                if vco >= 202_000_000 {
                    break;
                }
                div_i += 2;
            }
            let n = vco / 48_000_000;
            let fract = 0x200000u64 * (vco % 48_000_000) / 48_000_000;

            let fmt_nibble: u32 = match self.format {
                MiriPacketFormat::Fmt252S16 => 0x01,
                MiriPacketFormat::Fmt336S16 => 0x05,
                MiriPacketFormat::Fmt384S16 => 0x09,
                MiriPacketFormat::Fmt504S16 => 0x0d,
            };

            let mut reg3: u32 = 0x03;
            reg3 |= (((div_i / 2 - 1) as u32) & 0x07) << 2;
            reg3 |= (((fract >> 20) as u32) & 0x01) << 7;
            reg3 |= ((n as u32) & 0x0f) << 8;
            reg3 |= fmt_nibble << 12;
            reg3 |= 1 << 16;

            let reg4: u32 = (fract as u32) & 0x0f_ffff;
            self.write_reg(0x04, reg4).await?;
            self.write_reg(0x03, reg3).await
        }

        pub async fn set_center_freq(
            &mut self,
            freq_hz: u64,
            antenna_port: u8,
            bias_tee: bool,
        ) -> Result<(), String> {
            let (band, reg8, reg0, reg5, reg2, reg3, regd) = compute_msi001_tuning_regs(
                freq_hz,
                self.sample_rate_hz,
                self.sdrplay_flavour,
                antenna_port,
            );
            self.band = band;
            self.reg8 = reg8;

            let bias_bit = if bias_tee { 1u32 << (3 + 8) } else { 0 };
            self.write_reg(0x08, self.reg8 | bias_bit).await?;
            self.write_reg(0x09, 0x0e).await?;
            self.write_reg(0x09, reg3).await?;
            self.write_reg(0x09, reg0).await?;
            self.write_reg(0x09, reg5).await?;
            self.write_reg(0x09, reg2).await?;
            self.write_reg(0x09, regd).await
        }

        pub async fn set_gains_and_notches(
            &self,
            total_gain_db: i32,
            lna_enable: bool,
            fm_dab_notch: bool,
            bias_tee: bool,
        ) -> Result<(), String> {
            let g = total_gain_db.clamp(0, 102);
            let (gr_lna, gr_mixbuf, gr_mixer, gr_bb) = if g >= 43 && lna_enable {
                (0u32, 0u32, 0u32, (59 - (g - 43)).clamp(0, 59) as u32)
            } else if g >= 19 {
                (1u32, 3u32, 0u32, (59 - (g - 19)).clamp(0, 59) as u32)
            } else {
                (1u32, 3u32, 1u32, (59 - g).clamp(0, 59) as u32)
            };

            let mut reg1: u32 = 0x01 | (gr_bb << 4);
            match self.band {
                MiriBand::Am1 => reg1 |= (gr_mixbuf & 0x03) << 10,
                MiriBand::Am2 => reg1 |= (if gr_mixbuf == 0 { 0 } else { 3 }) << 10,
                _ => reg1 |= gr_lna << 13,
            }
            reg1 |= gr_mixer << 12;
            // Periodic DC offset calibration
            reg1 |= 0x04 << 14;
            self.write_reg(0x09, reg1).await?;

            let reg6: u32 = 0x06 | (0x1f << 4) | (0x400 << 10);
            self.write_reg(0x09, reg6).await?;

            let bias_bit = if bias_tee { 1u32 << (3 + 8) } else { 0 };
            let notch_mask = if fm_dab_notch { (1u32 << 8) | (1u32 << 10) } else { 0 };
            let _ = self
                .write_reg(0x08, (self.reg8 | bias_bit) ^ notch_mask)
                .await;
            Ok(())
        }

        pub async fn start_stream(&self) -> Result<(), String> {
            self.ctrl_out(CMD_START_STREAMING, 0, 0).await
        }

        pub async fn stop_stream(&self) -> Result<(), String> {
            let _ = self.ctrl_out(CMD_STOP_STREAMING, 0, 0).await;
            let _ = self.write_reg(0x03, 0x010000).await;
            Ok(())
        }
    }
}
