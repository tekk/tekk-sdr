//! User-space WebUSB driver for **Nuand bladeRF 1.0** (`x40` / `x115`, `2cf0:5246` & legacy `1d50:6066`)
//! and **Nuand bladeRF 2.0 micro** (`xA4` / `xA5` / `xA9`, `2cf0:5250`).
//!
//! Implements the Nuand FX3 USB vendor commands (`firmware_common/bladeRF.h`),
//! 16-byte NIOS-II FPGA peripheral control packets on EP `0x02` / `0x82`,
//! and `SC16 Q11` 12-bit signed complex I/Q unpacking from Sample Bulk IN EP `0x81`.

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 11504, "productId": 21062},
    {"vendorId": 11504, "productId": 21072},
    {"vendorId": 7504, "productId": 24678}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (2_000_000, "2.00 MS/s"),
    (4_000_000, "4.00 MS/s"),
    (8_000_000, "8.00 MS/s"),
    (10_000_000, "10.00 MS/s"),
    (16_000_000, "16.00 MS/s"),
    (20_000_000, "20.00 MS/s"),
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    matches!(
        (vid, pid),
        (0x2cf0, 0x5246) // bladeRF 1.0 (LMS6002D)
            | (0x2cf0, 0x5250) // bladeRF 2.0 micro (AD9361)
            | (0x1d50, 0x6066) // bladeRF 1.0 legacy VID
    )
}

pub fn variant_name(vid: u16, pid: u16) -> &'static str {
    match (vid, pid) {
        (0x2cf0, 0x5250) => "bladeRF 2.0 micro (AD9361)",
        _ => "bladeRF 1.0 (LMS6002D)",
    }
}

/// Encodes a 16-byte Nuand NIOS-II `pkt_8x32` register write request (`magic = 'N' = 0x4E`).
pub fn encode_nios_8x32_write(target_id: u8, addr: u8, data: u32) -> [u8; 16] {
    let mut pkt = [0u8; 16];
    pkt[0] = 0x4E; // NIOS_PKT_8x32_MAGIC ('N')
    pkt[1] = target_id | 0x80; // Write flag
    pkt[2] = 1; // 1 sub-block
    pkt[4] = addr;
    pkt[5..9].copy_from_slice(&data.to_le_bytes());
    pkt
}

/// Encodes a 16-byte Nuand NIOS-II `pkt_retune` / `rfic` RX frequency retune packet (`magic = 'T' = 0x54` / `'K'`).
pub fn encode_nios_retune_rx(freq_hz: u64, is_bladerf2: bool) -> [u8; 16] {
    let mut pkt = [0u8; 16];
    if is_bladerf2 {
        // bladeRF 2.0 micro RFIC command packet ('K' = 0x4B, subcmd = RX_FREQ)
        pkt[0] = 0x4B;
        pkt[1] = 0x81; // Write RX channel 0 frequency
        pkt[4..12].copy_from_slice(&freq_hz.to_le_bytes());
    } else {
        // bladeRF 1.0 LMS6002D retune packet ('T' = 0x54, RX flag)
        pkt[0] = 0x54;
        pkt[1] = 0x01; // RX module
        // Timestamp = 0xFFFFFFFFFFFFFFFF (immediate retune)
        pkt[2..10].fill(0xff);
        let khz = (freq_hz / 1_000) as u32;
        pkt[10..14].copy_from_slice(&khz.to_le_bytes());
    }
    pkt
}

/// Converts Nuand bladeRF `SC16 Q11` (`int16` LE pairs where bits `[11:0]` carry signed 12-bit
/// two's-complement I and Q in `[-2048, +2047]` and bits `[15:12]` may carry metadata flags)
/// into normalized `Complex32`.
pub fn convert_sc16_q11_iq(bytes: &[u8], out: &mut Vec<Complex32>) {
    out.clear();
    out.reserve(bytes.len() / 4);
    let scale = 1.0 / 2048.0f32;

    for q in bytes.chunks_exact(4) {
        let raw_i = u16::from_le_bytes([q[0], q[1]]);
        let raw_q = u16::from_le_bytes([q[2], q[3]]);
        // Sign-extend 12-bit two's-complement (bits 11..0), stripping upper 4 metadata bits
        let s_i = (((raw_i << 4) as i16) >> 4) as f32 * scale;
        let s_q = (((raw_q << 4) as i16) >> 4) as f32 * scale;
        out.push(Complex32::new(s_i, s_q));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_bladerf_sc16_q11_stripping_metadata_nibble() {
        // +1024 with upper metadata nibble 0xA -> 0xA400; -1024 (0x0C00 in 12-bit) with metadata 0x5 -> 0x5C00
        let mut raw = Vec::new();
        raw.extend_from_slice(&0xA400u16.to_le_bytes());
        raw.extend_from_slice(&0x5C00u16.to_le_bytes());

        let mut iq = Vec::new();
        convert_sc16_q11_iq(&raw, &mut iq);
        assert_eq!(iq.len(), 1);
        assert!((iq[0].re - 0.5).abs() < 1e-4);
        assert!((iq[0].im + 0.5).abs() < 1e-4);
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use super::{encode_nios_8x32_write, encode_nios_retune_rx, variant_name};
    use crate::hardware::webusb::io;

    const BLADE_USB_CMD_QUERY_VERSION: u8 = 0;
    const BLADE_USB_CMD_QUERY_FPGA_STATUS: u8 = 1;
    const BLADE_USB_CMD_RF_RX: u8 = 4;

    pub struct BladeRfUsb {
        pub dev_id: u32,
        pub model_name: &'static str,
        pub is_bladerf2: bool,
        pub sample_in_ep: u8,
        pub periph_out_ep: u8,
        pub periph_in_ep: u8,
        pub fx3_version: (u16, u16),
    }

    impl BladeRfUsb {
        pub async fn open(dev_id: u32, vid: u16, pid: u16) -> Result<Self, String> {
            let is_bladerf2 = (vid, pid) == (0x2cf0, 0x5250);
            // Alt-setting 1 is USB_IF_RF_LINK on bladeRF FX3 firmware
            let claimed = match io::open_and_claim(dev_id, 1, 0, 1).await {
                Ok(c) => c,
                Err(_) => io::open_and_claim(dev_id, 1, 0, -1).await?,
            };

            let mut fx3_version = (2, 4);
            if let Ok(v) = io::vendor_in(dev_id, BLADE_USB_CMD_QUERY_VERSION, 0, 0, 4).await {
                if v.len() == 4 {
                    fx3_version = (
                        u16::from_le_bytes([v[0], v[1]]),
                        u16::from_le_bytes([v[2], v[3]]),
                    );
                }
            }

            if let Ok(fpga) = io::vendor_in(dev_id, BLADE_USB_CMD_QUERY_FPGA_STATUS, 0, 0, 4).await {
                let loaded = fpga.first().copied().unwrap_or(1);
                if loaded == 0 {
                    return Err(
                        "bladeRF FPGA bitstream is not loaded yet. Flash an autoload FPGA image (`bladeRF-cli -L`) or load it once before streaming over WebUSB."
                            .to_string(),
                    );
                }
            }

            Ok(Self {
                dev_id,
                model_name: variant_name(vid, pid),
                is_bladerf2,
                sample_in_ep: if claimed.bulk_in_ep > 0 { claimed.bulk_in_ep } else { 1 },
                periph_out_ep: 2,
                periph_in_ep: 2,
                fx3_version,
            })
        }

        async fn nios_command(&self, pkt: &[u8; 16]) {
            if io::bulk_out(self.dev_id, self.periph_out_ep, pkt).await.is_ok() {
                let _ = io::bulk_in(self.dev_id, self.periph_in_ep, 16).await;
            }
        }

        pub async fn set_sample_rate(&self, rate_hz: u32) -> Result<(), String> {
            let pkt = if self.is_bladerf2 {
                let mut p = [0u8; 16];
                p[0] = 0x4B;
                p[1] = 0x83; // RFIC RX_SAMPLERATE
                p[4..8].copy_from_slice(&rate_hz.to_le_bytes());
                p
            } else {
                // Si5338 RX clock divider via NIOS 8x32 target 0x02
                encode_nios_8x32_write(0x02, 0x10, rate_hz)
            };
            self.nios_command(&pkt).await;
            Ok(())
        }

        pub async fn set_center_freq(&self, freq_hz: u64) -> Result<(), String> {
            let min_f = if self.is_bladerf2 { 47_000_000 } else { 60_000 };
            let max_f = if self.is_bladerf2 { 6_000_000_000 } else { 3_800_000_000 };
            let pkt = encode_nios_retune_rx(freq_hz.clamp(min_f, max_f), self.is_bladerf2);
            self.nios_command(&pkt).await;
            Ok(())
        }

        pub async fn set_gains_and_biastee(
            &self,
            agc: bool,
            gain_db: i32,
            bias_tee: bool,
        ) -> Result<(), String> {
            if self.is_bladerf2 {
                let mut p_agc = [0u8; 16];
                p_agc[0] = 0x4B;
                p_agc[1] = 0x85; // RX_GAINMODE
                p_agc[4] = if agc { 1 } else { 0 };
                self.nios_command(&p_agc).await;

                if !agc {
                    let mut p_g = [0u8; 16];
                    p_g[0] = 0x4B;
                    p_g[1] = 0x86; // RX_GAIN
                    p_g[4..8].copy_from_slice(&gain_db.clamp(-15, 60).to_le_bytes());
                    self.nios_command(&p_g).await;
                }

                // RFFE control register bit for RX Bias-T on bladeRF 2.0 micro
                let b_pkt = encode_nios_8x32_write(0x06, 0x00, if bias_tee { 1 << 18 } else { 0 });
                self.nios_command(&b_pkt).await;
            } else {
                // LMS6002D LNA + RXVGA1/RXVGA2 via target 0x04
                let g = gain_db.clamp(0, 60) as u32;
                let g_pkt = encode_nios_8x32_write(0x04, 0x75, g);
                self.nios_command(&g_pkt).await;
            }
            Ok(())
        }

        pub async fn set_rx_enable(&self, enable: bool) -> Result<(), String> {
            let val = if enable { 1u16 } else { 0u16 };
            let _ = io::vendor_in(self.dev_id, BLADE_USB_CMD_RF_RX, val, 0, 4).await?;
            Ok(())
        }
    }
}
