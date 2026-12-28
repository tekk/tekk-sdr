//! User-space WebUSB driver for **LimeSDR-USB** (`1d50:6108`, Cypress FX3 + LMS7002M) and
//! **LimeSDR-Mini v1 / v2** (`0403:601f`, FTDI FT601 USB 3.0 FIFO + LMS7002M).
//!
//! Implements the open-source `LimeSuite` **LMS64C** fixed 64-byte control packet protocol
//! (`CMD_GET_INFO = 0x00`, `CMD_LMS7002_WR = 0x21`, `CMD_USB_FIFO_RST = 0x40`,
//! `CMD_BRDSPI_WR = 0x55`) and the **4096-byte FPGA MIMO stream frame unpacker**
//! (16-byte packet header + 4080 bytes of packed 12-bit or 16-bit signed I/Q samples).

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 7504, "productId": 24840},
    {"vendorId": 1027, "productId": 24607},
    {"vendorId": 1204, "productId": 34323}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (2_000_000, "2.00 MS/s"),
    (4_000_000, "4.00 MS/s"),
    (5_000_000, "5.00 MS/s"),
    (8_000_000, "8.00 MS/s"),
    (10_000_000, "10.00 MS/s"),
    (15_360_000, "15.36 MS/s"),
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    matches!(
        (vid, pid),
        (0x1d50, 0x6108) // LimeSDR-USB (FX3)
            | (0x0403, 0x601f) // LimeSDR-Mini v1/v2 (FT601)
            | (0x04b4, 0x8613) // StreamEngine FX2/FX3 Lime variant
    )
}

pub fn variant_name(vid: u16, pid: u16) -> &'static str {
    match (vid, pid) {
        (0x1d50, 0x6108) => "LimeSDR-USB (FX3)",
        (0x0403, 0x601f) => "LimeSDR-Mini (FT601)",
        _ => "LimeSDR (LMS7002M)",
    }
}

/// Builds a 64-byte `LMS64C` command packet (`[cmd, 0, blocks, periph_id, 0, 0, 0, 0, payload...]`).
pub fn encode_lms64c_packet(cmd: u8, blocks: u8, periph_id: u8, payload: &[u8]) -> [u8; 64] {
    let mut pkt = [0u8; 64];
    pkt[0] = cmd;
    pkt[1] = 0;
    pkt[2] = blocks;
    pkt[3] = periph_id;
    let copy_len = payload.len().min(56);
    pkt[8..8 + copy_len].copy_from_slice(&payload[..copy_len]);
    pkt
}

/// Builds a 64-byte `CMD_LMS7002_WR` (`0x21`) or `CMD_BRDSPI_WR` (`0x55`) register write packet
/// containing up to 14 `(addr_u16_be, val_u16_be)` SPI register pairs (MSB bit 15 = 1 for write).
pub fn encode_lms_spi_writes(cmd: u8, regs: &[(u16, u16)]) -> [u8; 64] {
    let count = regs.len().min(14);
    let mut payload = [0u8; 56];
    for (i, &(addr, val)) in regs.iter().take(count).enumerate() {
        let w_addr = addr | 0x8000;
        payload[i * 4] = (w_addr >> 8) as u8;
        payload[i * 4 + 1] = (w_addr & 0xff) as u8;
        payload[i * 4 + 2] = (val >> 8) as u8;
        payload[i * 4 + 3] = (val & 0xff) as u8;
    }
    encode_lms64c_packet(cmd, count as u8, 0, &payload[..count * 4])
}

/// Unpacks 4096-byte LimeSDR FPGA stream packets:
/// - Bytes `[0..16]`: FPGA packet header (`reserved[0]`, `pkt_flags`, `counter_u64_le`)
/// - Bytes `[16..4096]`: `4080` bytes containing either:
///   - Compressed **12-bit** signed I/Q pairs (`bit 4` of `hdr[0]` == 1, `1360` I/Q pairs per 4096B packet, 3 bytes per sample pair/triplet)
///   - Uncompressed **16-bit** (`12-bit` LSB/MSB-aligned `i16` LE, `1020` I/Q pairs per 4096B packet)
pub fn unpack_lime_fpga_packets(bytes: &[u8], compressed_12bit: bool, out: &mut Vec<Complex32>) {
    out.clear();
    if bytes.len() < 4096 {
        // Fallback if unframed raw 16-bit IQ words arrive
        let s16 = 1.0 / 2048.0f32;
        for q in bytes.chunks_exact(4) {
            let i = (i16::from_le_bytes([q[0], q[1]]) >> 4) as f32 * s16;
            let qv = (i16::from_le_bytes([q[2], q[3]]) >> 4) as f32 * s16;
            out.push(Complex32::new(i, qv));
        }
        return;
    }

    let blocks = bytes.len() / 4096;
    if compressed_12bit {
        out.reserve(blocks * 1360);
        let scale = 1.0 / 32768.0f32;
        for pkt in bytes.chunks_exact(4096) {
            let body = &pkt[16..4096];
            // 3 bytes -> two 12-bit signed values (I, Q) sign-extended to i16
            for t in body.chunks_exact(3) {
                let i16_i = (((t[0] as u16) << 4) | (((t[1] & 0x0f) as u16) << 12)) as i16;
                let i16_q = (((t[1] & 0xf0) as u16) | ((t[2] as u16) << 8)) as i16;
                out.push(Complex32::new(i16_i as f32 * scale, i16_q as f32 * scale));
            }
        }
    } else {
        out.reserve(blocks * 1020);
        let scale = 1.0 / 2048.0f32;
        for pkt in bytes.chunks_exact(4096) {
            let body = &pkt[16..4096];
            for q in body.chunks_exact(4) {
                let raw_i = i16::from_le_bytes([q[0], q[1]]);
                let raw_q = i16::from_le_bytes([q[2], q[3]]);
                out.push(Complex32::new(raw_i as f32 * scale, raw_q as f32 * scale));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_lms64c_spi_write_and_unpacks_4096_frame() {
        let pkt = encode_lms_spi_writes(0x21, &[(0x0020, 0xFFFD)]);
        assert_eq!(pkt[0], 0x21);
        assert_eq!(pkt[2], 1);
        assert_eq!(pkt[8], 0x80);
        assert_eq!(pkt[9], 0x20);
        assert_eq!(pkt[10], 0xFF);
        assert_eq!(pkt[11], 0xFD);

        let mut frame = vec![0u8; 4096];
        frame[16..19].copy_from_slice(&[0x00, 0x04, 0xfc]);
        let mut iq = Vec::new();
        unpack_lime_fpga_packets(&frame, true, &mut iq);
        assert_eq!(iq.len(), 1360);
        assert!(iq[0].re > 0.0 && iq[0].im < 0.0);
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use super::{encode_lms64c_packet, encode_lms_spi_writes, variant_name};
    use crate::hardware::webusb::io;

    const CMD_GET_INFO: u8 = 0x00;
    const CMD_LMS7002_WR: u8 = 0x21;
    const CMD_USB_FIFO_RST: u8 = 0x40;
    const CMD_BRDSPI_WR: u8 = 0x55;

    pub struct LimeSdrUsb {
        pub dev_id: u32,
        pub model_name: &'static str,
        pub is_ft601: bool,
        pub ctrl_out_ep: u8,
        pub ctrl_in_ep: u8,
        pub stream_in_ep: u8,
        pub fw_version: u8,
        pub hw_revision: u8,
    }

    impl LimeSdrUsb {
        pub async fn open(dev_id: u32, vid: u16, pid: u16) -> Result<Self, String> {
            let is_ft601 = (vid, pid) == (0x0403, 0x601f);
            let claimed = io::open_and_claim(dev_id, 1, 0, -1).await?;

            // LimeSDR-USB FX3 uses EP 0x0F/0x8F for LMS64C control and EP 0x81 for RX stream;
            // LimeSDR-Mini FT601 uses EP 0x02/0x82 for LMS64C control and EP 0x83 for RX stream.
            let (ctrl_out_ep, ctrl_in_ep, stream_in_ep) = if is_ft601 {
                (2, 2, 3)
            } else {
                (
                    if claimed.bulk_out_ep > 0 { claimed.bulk_out_ep } else { 15 },
                    15,
                    if claimed.bulk_in_ep > 0 && claimed.bulk_in_ep != 15 {
                        claimed.bulk_in_ep
                    } else {
                        1
                    },
                )
            };

            let mut s = Self {
                dev_id,
                model_name: variant_name(vid, pid),
                is_ft601,
                ctrl_out_ep,
                ctrl_in_ep,
                stream_in_ep,
                fw_version: 0,
                hw_revision: 0,
            };

            if let Ok(resp) = s.transact_lms64c(&encode_lms64c_packet(CMD_GET_INFO, 0, 0, &[])).await {
                s.fw_version = resp[8];
                s.hw_revision = resp[11];
            }
            Ok(s)
        }

        async fn transact_lms64c(&self, pkt: &[u8; 64]) -> Result<[u8; 64], String> {
            io::bulk_out(self.dev_id, self.ctrl_out_ep, pkt).await?;
            let rx = io::bulk_in(self.dev_id, self.ctrl_in_ep, 64).await?;
            let mut out = [0u8; 64];
            let n = rx.len().min(64);
            out[..n].copy_from_slice(&rx[..n]);
            Ok(out)
        }

        pub async fn configure_rx(
            &self,
            freq_hz: u64,
            sample_rate_hz: u32,
            total_gain_db: u8,
            lna_path: u8, // 0 = Auto, 1 = LNAH (>1.5G), 2 = LNAL (<1.5G), 3 = LNAW (Wideband)
        ) -> Result<(), String> {
            let f = freq_hz.clamp(100_000, 3_800_000_000);
            let ref_clk = if self.is_ft601 { 40_000_000u64 } else { 30_720_000u64 };

            // Choose LMS7002M SXR VCO divider (`2^(div_log2 + 1)`) targeting 3.8..7.7 GHz VCO
            let mut div_code: u16 = 0;
            let mut lo_mult: u64 = 2;
            for code in 0..6u16 {
                let mult = 2u64 << code;
                let fvco = f * mult;
                if (3_800_000_000..=7_700_000_000).contains(&fvco) {
                    div_code = code;
                    lo_mult = mult;
                    break;
                }
            }
            let fvco = f * lo_mult;
            let n_int = (fvco / ref_clk).saturating_sub(4) as u16;
            let n_frac = (((fvco % ref_clk) << 20) / ref_clk) as u32;

            // Select LNA active path bits (RFE 0x010D bits [8:7]: 1=LNAH, 2=LNAL, 3=LNAW)
            let sel_path: u16 = match lna_path {
                1 => 1,
                2 => 2,
                3 => 3,
                _ => {
                    if f >= 1_500_000_000 {
                        1
                    } else if f <= 700_000_000 {
                        3
                    } else {
                        2
                    }
                }
            };

            let g = total_gain_db.min(73);
            let g_lna: u16 = ((g.min(30) / 2) + 1).min(15) as u16;
            let g_tia: u16 = if g >= 42 { 3 } else if g >= 24 { 2 } else { 1 };
            let g_pga: u16 = (g.saturating_sub(30)).min(31) as u16;

            let dec_pow = (30_720_000u32 / sample_rate_hz.max(1_000_000))
                .next_power_of_two()
                .trailing_zeros()
                .min(4) as u16;

            // Program Channel A + SXR registers on LMS7002M
            let sxr_regs = [
                (0x0020, 0xFFFD), // MAC = Ch A + SXR
                (0x010C, 0x88FD), // Enable RFE LNA/Mixer/TIA
                (0x010D, 0x009E | (sel_path << 7)),
                (0x0113, (g_lna << 6) | (g_tia << 0)),
                (0x0119, 0x3180 | g_pga),
                (0x0020, 0xFFFE), // MAC = SXR synthesizer
                (0x011C, 0x8AD3),
                (0x011D, (n_frac & 0xffff) as u16),
                (0x011E, ((n_int & 0x03ff) << 4) | (((n_frac >> 16) & 0x0f) as u16)),
                (0x0121, 0x3404 | ((div_code + 1) << 6)),
                (0x0020, 0xFFFD), // Back to Ch A TSP
                (0x0403, (dec_pow << 12)),
            ];
            let _ = self
                .transact_lms64c(&encode_lms_spi_writes(CMD_LMS7002_WR, &sxr_regs))
                .await;
            Ok(())
        }

        pub async fn start_stream(&self, compressed_12bit: bool) -> Result<(), String> {
            // Reset USB FIFO
            let _ = self
                .transact_lms64c(&encode_lms64c_packet(CMD_USB_FIFO_RST, 1, 0, &[0x01]))
                .await;
            let _ = self
                .transact_lms64c(&encode_lms64c_packet(CMD_USB_FIFO_RST, 1, 0, &[0x00]))
                .await;

            // FPGA BRDSPI stream enable (reg 0x0007 = Ch A, reg 0x0008 = 12b/16b format, reg 0x000A = RX_EN)
            let smpl_width: u16 = if compressed_12bit { 0x0002 } else { 0x0000 };
            let fpga_start = [
                (0x000A, 0x0000),
                (0x0007, 0x0001),
                (0x0008, 0x0100 | smpl_width),
                (0x000A, 0x0001),
            ];
            let _ = self
                .transact_lms64c(&encode_lms_spi_writes(CMD_BRDSPI_WR, &fpga_start))
                .await;
            Ok(())
        }

        pub async fn stop_stream(&self) {
            let _ = self
                .transact_lms64c(&encode_lms_spi_writes(CMD_BRDSPI_WR, &[(0x000A, 0x0000)]))
                .await;
        }
    }
}
