//! User-space ADALM-Pluto (PlutoSDR) WebUSB IIOD driver in pure Rust.
//! Communicates directly with PlutoSDR's vendor-specific IIO USB interface (0x0456:0xb673)
//! to configure `ad9361-phy` attributes and stream RX I/Q buffers from `cf-ad9361-lpc`.

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 1110, "productId": 46707}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (1_000_000, "1.0 MS/s"),
    (2_000_000, "2.0 MS/s"),
    (2_400_000, "2.4 MS/s"),
    (3_072_000, "3.072 MS/s"),
    (4_000_000, "4.0 MS/s"),
    (6_144_000, "6.144 MS/s"),
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    (vid, pid) == (0x0456, 0xb673)
}

/// Converts AD9361 12-bit/16-bit signed little-endian I/Q samples (`cf-ad9361-lpc`) to `Complex32`.
pub fn convert_ad9361_i16_iq(bytes: &[u8], out: &mut Vec<Complex32>) {
    out.clear();
    out.reserve(bytes.len() / 4);
    // AD9361 LPC buffer holds 12-bit signed values in int16 words (-2048..2047)
    let scale = 1.0 / 2048.0f32;
    for c in bytes.chunks_exact(4) {
        let i = i16::from_le_bytes([c[0], c[1]]) as f32 * scale;
        let q = i16::from_le_bytes([c[2], c[3]]) as f32 * scale;
        out.push(Complex32::new(i.clamp(-1.0, 1.0), q.clamp(-1.0, 1.0)));
    }
}

/// Builds an IIOD ASCII `WRITEATTR` command + payload block.
pub fn build_iiod_writeattr(
    device: &str,
    dir_and_chan: &str,
    attr: &str,
    val: &str,
) -> Vec<u8> {
    let payload = format!("{val}\n");
    let mut cmd = format!(
        "WRITEATTR {} {} {} {}\r\n",
        device,
        dir_and_chan,
        attr,
        payload.len()
    )
    .into_bytes();
    cmd.extend_from_slice(payload.as_bytes());
    cmd
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use super::build_iiod_writeattr;
    use crate::hardware::webusb::io;

    const IIOD_USB_REQ_RESET_PIPES: u8 = 0;
    const IIOD_USB_REQ_OPEN_PIPE: u8 = 1;
    const IIOD_USB_REQ_CLOSE_PIPE: u8 = 2;

    pub struct PlutoSdrUsb {
        pub dev_id: u32,
        pub iface_num: u8,
        pub bulk_in_ep: u8,
        pub bulk_out_ep: u8,
        buffer_opened: bool,
    }

    impl PlutoSdrUsb {
        pub async fn open(dev_id: u32) -> Result<Self, String> {
            // preferred_interface = 255 auto-selects PlutoSDR's vendor-specific 0xFF IIO interface
            let claimed = io::open_and_claim(dev_id, 1, 255, -1).await?;
            let _ = io::vendor_iface_out(
                dev_id,
                IIOD_USB_REQ_RESET_PIPES,
                0,
                claimed.interface_number as u16,
                &[],
            )
            .await;
            let _ = io::vendor_iface_out(
                dev_id,
                IIOD_USB_REQ_OPEN_PIPE,
                0,
                claimed.interface_number as u16,
                &[],
            )
            .await;

            Ok(Self {
                dev_id,
                iface_num: claimed.interface_number,
                bulk_in_ep: claimed.bulk_in_ep,
                bulk_out_ep: claimed.bulk_out_ep,
                buffer_opened: false,
            })
        }

        async fn exec_iiod_cmd(&self, cmd: &[u8]) -> Result<(), String> {
            io::bulk_out(self.dev_id, self.bulk_out_ep, cmd).await?;
            // Drain integer status line from IIOD
            let _ = io::bulk_in(self.dev_id, self.bulk_in_ep, 64).await;
            Ok(())
        }

        pub async fn configure_ad9361(
            &self,
            freq_hz: u64,
            sample_rate_hz: u32,
            auto_gain: bool,
            gain_db: i32,
        ) -> Result<(), String> {
            let lo = freq_hz.clamp(70_000_000, 6_000_000_000);
            let sr = sample_rate_hz.clamp(521_000, 20_000_000);
            let bw = ((sr as u64 * 85) / 100).clamp(200_000, 20_000_000);

            self.exec_iiod_cmd(&build_iiod_writeattr(
                "ad9361-phy",
                "OUTPUT altvoltage0",
                "frequency",
                &lo.to_string(),
            ))
            .await?;

            self.exec_iiod_cmd(&build_iiod_writeattr(
                "ad9361-phy",
                "INPUT voltage0",
                "sampling_frequency",
                &sr.to_string(),
            ))
            .await?;

            self.exec_iiod_cmd(&build_iiod_writeattr(
                "ad9361-phy",
                "INPUT voltage0",
                "rf_bandwidth",
                &bw.to_string(),
            ))
            .await?;

            let agc_mode = if auto_gain { "slow_attack" } else { "manual" };
            self.exec_iiod_cmd(&build_iiod_writeattr(
                "ad9361-phy",
                "INPUT voltage0",
                "gain_control_mode",
                agc_mode,
            ))
            .await?;

            if !auto_gain {
                self.exec_iiod_cmd(&build_iiod_writeattr(
                    "ad9361-phy",
                    "INPUT voltage0",
                    "hardwaregain",
                    &gain_db.clamp(-3, 71).to_string(),
                ))
                .await?;
            }
            Ok(())
        }

        pub async fn open_rx_buffer(&mut self, samples_per_buf: usize) -> Result<(), String> {
            let cmd = format!("OPEN cf-ad9361-lpc {} 00000003\r\n", samples_per_buf);
            self.exec_iiod_cmd(cmd.as_bytes()).await?;
            self.buffer_opened = true;
            Ok(())
        }

        pub async fn read_rx_chunk(&self, byte_count: usize) -> Result<Vec<u8>, String> {
            let cmd = format!("READBUF cf-ad9361-lpc {}\r\n", byte_count);
            io::bulk_out(self.dev_id, self.bulk_out_ep, cmd.as_bytes()).await?;

            // IIOD replies with `<byte_len>\n<channel_mask>\n` followed by `<byte_len>` binary IQ bytes
            let mut raw = io::bulk_in(self.dev_id, self.bulk_in_ep, (byte_count + 128) as u32).await?;
            if let Some(nl1) = raw.iter().position(|&b| b == b'\n') {
                let len_str = std::str::from_utf8(&raw[..nl1]).unwrap_or("").trim();
                if let Ok(expected_bytes) = len_str.parse::<usize>() {
                    // Check optional 8-char hex mask line right after first newline
                    let mut data_start = nl1 + 1;
                    if let Some(rel_nl2) = raw[data_start..]
                        .iter()
                        .take(12)
                        .position(|&b| b == b'\n')
                    {
                        let mask_candidate = &raw[data_start..data_start + rel_nl2];
                        if mask_candidate
                            .iter()
                            .all(|b| b.is_ascii_hexdigit() || *b == b'\r')
                        {
                            data_start += rel_nl2 + 1;
                        }
                    }
                    let mut payload = raw.split_off(data_start);
                    while payload.len() < expected_bytes {
                        let more = io::bulk_in(
                            self.dev_id,
                            self.bulk_in_ep,
                            (expected_bytes - payload.len()) as u32,
                        )
                        .await?;
                        if more.is_empty() {
                            break;
                        }
                        payload.extend_from_slice(&more);
                    }
                    payload.truncate(expected_bytes);
                    return Ok(payload);
                }
            }
            Ok(Vec::new())
        }

        pub async fn close_rx_buffer(&mut self) {
            if self.buffer_opened {
                self.buffer_opened = false;
                let _ = self.exec_iiod_cmd(b"CLOSE cf-ad9361-lpc\r\n").await;
            }
            let _ = io::vendor_iface_out(
                self.dev_id,
                IIOD_USB_REQ_CLOSE_PIPE,
                0,
                self.iface_num as u16,
                &[],
            )
            .await;
        }
    }
}
