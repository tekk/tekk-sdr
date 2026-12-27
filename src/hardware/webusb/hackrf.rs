//! User-space HackRF One / Jawbreaker / rad1o WebUSB driver in pure Rust.

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 7504, "productId": 24713},
    {"vendorId": 7504, "productId": 24651},
    {"vendorId": 7504, "productId": 52245}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (2_000_000, "2.0 MS/s"),
    (4_000_000, "4.0 MS/s"),
    (8_000_000, "8.0 MS/s"),
    (10_000_000, "10.0 MS/s"),
    (12_500_000, "12.5 MS/s"),
    (16_000_000, "16.0 MS/s"),
    (20_000_000, "20.0 MS/s"),
];

pub const BASEBAND_FILTERS_HZ: &[u32] = &[
    1_750_000, 2_500_000, 3_500_000, 5_000_000, 5_500_000, 6_000_000, 7_000_000, 8_000_000,
    9_000_000, 10_000_000, 12_000_000, 14_000_000, 15_000_000, 20_000_000, 24_000_000, 28_000_000,
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    matches!((vid, pid), (0x1d50, 0x6089) | (0x1d50, 0x604b) | (0x1d50, 0xcc15))
}

pub fn snap_baseband_filter(requested_hz: u32) -> u32 {
    for &bw in BASEBAND_FILTERS_HZ.iter().rev() {
        if bw <= requested_hz {
            return bw;
        }
    }
    BASEBAND_FILTERS_HZ[0]
}

/// Converts signed 8-bit interleaved HackRF IQ samples into normalized `Complex32`.
pub fn convert_i8_iq(bytes: &[u8], out: &mut Vec<Complex32>) {
    let pairs = bytes.len() / 2;
    out.clear();
    out.reserve(pairs);
    let scale = 1.0 / 128.0f32;
    for chunk in bytes.chunks_exact(2) {
        let i = (chunk[0] as i8 as f32) * scale;
        let q = (chunk[1] as i8 as f32) * scale;
        out.push(Complex32::new(i, q));
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use super::snap_baseband_filter;
    use crate::hardware::webusb::io;

    const REQ_SET_TRANSCEIVER_MODE: u8 = 1;
    const REQ_SAMPLE_RATE_SET: u8 = 6;
    const REQ_BASEBAND_FILTER_BW_SET: u8 = 7;
    const REQ_SET_FREQ: u8 = 16;
    const REQ_AMP_ENABLE: u8 = 17;
    const REQ_SET_LNA_GAIN: u8 = 19;
    const REQ_SET_VGA_GAIN: u8 = 20;
    const REQ_ANTENNA_ENABLE: u8 = 23;

    pub struct HackRfUsb {
        pub dev_id: u32,
        pub bulk_in_ep: u8,
    }

    impl HackRfUsb {
        pub async fn open(dev_id: u32) -> Result<Self, String> {
            let claimed = io::open_and_claim(dev_id, 1, 0, -1).await?;
            Ok(Self {
                dev_id,
                bulk_in_ep: claimed.bulk_in_ep,
            })
        }

        pub async fn set_rx_mode(&self, rx_on: bool) -> Result<(), String> {
            let mode = if rx_on { 1u16 } else { 0u16 };
            io::vendor_out(self.dev_id, REQ_SET_TRANSCEIVER_MODE, mode, 0, &[]).await
        }

        pub async fn set_sample_rate(&self, sample_rate_hz: u32) -> Result<(), String> {
            let mut payload = [0u8; 8];
            payload[0..4].copy_from_slice(&sample_rate_hz.to_le_bytes());
            payload[4..8].copy_from_slice(&1u32.to_le_bytes());
            io::vendor_out(self.dev_id, REQ_SAMPLE_RATE_SET, 0, 0, &payload).await?;

            let bw = snap_baseband_filter(((sample_rate_hz as u64 * 3) / 4) as u32);
            self.set_baseband_filter_bw(bw).await
        }

        pub async fn set_baseband_filter_bw(&self, bw_hz: u32) -> Result<(), String> {
            let snapped = snap_baseband_filter(bw_hz);
            let value = (snapped & 0xffff) as u16;
            let index = ((snapped >> 16) & 0xffff) as u16;
            io::vendor_out(self.dev_id, REQ_BASEBAND_FILTER_BW_SET, value, index, &[]).await
        }

        pub async fn set_center_freq(&self, freq_hz: u64) -> Result<(), String> {
            let clamped = freq_hz.clamp(1_000_000, 6_000_000_000);
            let freq_mhz = (clamped / 1_000_000) as u32;
            let freq_rem = (clamped % 1_000_000) as u32;
            let mut payload = [0u8; 8];
            payload[0..4].copy_from_slice(&freq_mhz.to_le_bytes());
            payload[4..8].copy_from_slice(&freq_rem.to_le_bytes());
            io::vendor_out(self.dev_id, REQ_SET_FREQ, 0, 0, &payload).await
        }

        pub async fn set_lna_gain(&self, db: u8) -> Result<(), String> {
            let aligned = (db.min(40) & !7) as u16;
            // HackRF firmware expects vendor IN (1 byte status) for SET_LNA_GAIN
            let _ = io::vendor_in(self.dev_id, REQ_SET_LNA_GAIN, 0, aligned, 1).await?;
            Ok(())
        }

        pub async fn set_vga_gain(&self, db: u8) -> Result<(), String> {
            let aligned = (db.min(62) & !1) as u16;
            let _ = io::vendor_in(self.dev_id, REQ_SET_VGA_GAIN, 0, aligned, 1).await?;
            Ok(())
        }

        pub async fn set_amp_enable(&self, enabled: bool) -> Result<(), String> {
            io::vendor_out(
                self.dev_id,
                REQ_AMP_ENABLE,
                if enabled { 1 } else { 0 },
                0,
                &[],
            )
            .await
        }

        pub async fn set_bias_tee(&self, enabled: bool) -> Result<(), String> {
            io::vendor_out(
                self.dev_id,
                REQ_ANTENNA_ENABLE,
                if enabled { 1 } else { 0 },
                0,
                &[],
            )
            .await
        }
    }
}
