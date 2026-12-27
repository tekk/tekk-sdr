//! User-space Airspy R2 / Airspy Mini WebUSB driver in pure Rust,
//! including real Fs/4 half-band Real-ADC-to-Complex-IQ digital downconverter.

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 7504, "productId": 24737}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (2_500_000, "2.50 MS/s (R2)"),
    (3_000_000, "3.00 MS/s (Mini)"),
    (6_000_000, "6.00 MS/s (Mini)"),
    (10_000_000, "10.00 MS/s (R2)"),
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    (vid, pid) == (0x1d50, 0x60a1)
}

/// Real Fs/4 Half-Band DDC converting Airspy's 12-bit unsigned real IF samples
/// (sampled at `2 * Fs_iq`) into decimated complex I/Q samples at `Fs_iq`.
#[derive(Debug, Clone)]
pub struct AirspyHalfbandDdc {
    delay_i: [f32; 8],
    delay_q: [f32; 4],
    dc_est: f32,
    pair_phase: bool,
}

impl Default for AirspyHalfbandDdc {
    fn default() -> Self {
        Self {
            delay_i: [0.0; 8],
            delay_q: [0.0; 4],
            dc_est: 0.0,
            pair_phase: false,
        }
    }
}

impl AirspyHalfbandDdc {
    // Symmetric 15-tap half-band FIR non-zero side taps (center tap = 0.5, even offsets = 0)
    const HB_TAPS: [f32; 4] = [-0.011234, 0.043188, -0.109542, 0.311859];

    pub fn process_u16_le_bytes(&mut self, bytes: &[u8], out: &mut Vec<Complex32>) {
        out.clear();
        out.reserve(bytes.len() / 4);
        let scale = 1.0 / 2048.0f32;

        // Airspy real samples arrive at 2*Fs_iq centered around Fs_adc/4.
        // Mixing by exp(-j * pi/2 * n) = [ +x0, -j*x1, -x2, +j*x3 ] separates even samples to I
        // and odd samples to Q before half-band decimation by 2.
        let mut idx = 0;
        while idx + 3 < bytes.len() {
            let raw0 = (u16::from_le_bytes([bytes[idx], bytes[idx + 1]]) & 0x0fff) as f32;
            let raw1 = (u16::from_le_bytes([bytes[idx + 2], bytes[idx + 3]]) & 0x0fff) as f32;
            idx += 4;

            let s0 = (raw0 - 2048.0) * scale;
            let s1 = (raw1 - 2048.0) * scale;
            self.dc_est = self.dc_est * 0.9995 + 0.00025 * (s0 + s1);
            let x0 = s0 - self.dc_est;
            let x1 = s1 - self.dc_est;

            let (even_i, odd_q) = if !self.pair_phase {
                (x0, -x1)
            } else {
                (-x0, x1)
            };
            self.pair_phase = !self.pair_phase;

            // Shift I history (8 even samples for 15-tap half-band non-zero branches)
            self.delay_i.copy_within(1..8, 0);
            self.delay_i[7] = even_i;

            // Shift Q history (center delayed tap aligns strictly with half-band midpoint)
            self.delay_q.copy_within(1..4, 0);
            self.delay_q[3] = odd_q;

            let filt_i = Self::HB_TAPS[0] * (self.delay_i[0] + self.delay_i[7])
                + Self::HB_TAPS[1] * (self.delay_i[1] + self.delay_i[6])
                + Self::HB_TAPS[2] * (self.delay_i[2] + self.delay_i[5])
                + Self::HB_TAPS[3] * (self.delay_i[3] + self.delay_i[4]);
            let filt_q = 0.5 * self.delay_q[0];

            out.push(Complex32::new(filt_i * 1.4, filt_q * 1.4));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn airspy_halfband_ddc_decimates_by_two() {
        let mut ddc = AirspyHalfbandDdc::default();
        let mut raw = Vec::new();
        for n in 0..64u16 {
            let sample = 2048u16.wrapping_add(((n % 4) * 100) & 0x0fff);
            raw.extend_from_slice(&sample.to_le_bytes());
        }
        let mut iq = Vec::new();
        ddc.process_u16_le_bytes(&raw, &mut iq);
        assert_eq!(iq.len(), 32);
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use crate::hardware::webusb::io;

    const REQ_RECEIVER_MODE: u8 = 1;
    const REQ_SET_FREQ: u8 = 13;
    const REQ_SET_LNA_GAIN: u8 = 14;
    const REQ_SET_MIXER_GAIN: u8 = 15;
    const REQ_SET_VGA_GAIN: u8 = 16;
    const REQ_SET_LNA_AGC: u8 = 17;
    const REQ_SET_MIXER_AGC: u8 = 18;
    const REQ_SET_RF_BIAS: u8 = 21;
    const REQ_SET_PACKING: u8 = 24;
    const REQ_SET_SAMPLERATE: u8 = 25;
    const REQ_GET_SAMPLERATES: u8 = 27;

    pub struct AirspyUsb {
        pub dev_id: u32,
        pub bulk_in_ep: u8,
        pub supported_rates: Vec<u32>,
    }

    impl AirspyUsb {
        pub async fn open(dev_id: u32) -> Result<Self, String> {
            let claimed = io::open_and_claim(dev_id, 1, 0, -1).await?;
            let mut s = Self {
                dev_id,
                bulk_in_ep: claimed.bulk_in_ep,
                supported_rates: Vec::new(),
            };
            // Disable 12-bit packing so ADC words arrive as 16-bit LE
            let _ = io::vendor_in(dev_id, REQ_SET_PACKING, 0, 0, 1).await;
            s.query_samplerates().await;
            Ok(s)
        }

        async fn query_samplerates(&mut self) {
            if let Ok(cnt_bytes) = io::vendor_in(self.dev_id, REQ_GET_SAMPLERATES, 0, 0, 4).await {
                if cnt_bytes.len() == 4 {
                    let cnt = u32::from_le_bytes([
                        cnt_bytes[0],
                        cnt_bytes[1],
                        cnt_bytes[2],
                        cnt_bytes[3],
                    ])
                    .min(16);
                    if cnt > 0 {
                        if let Ok(buf) = io::vendor_in(
                            self.dev_id,
                            REQ_GET_SAMPLERATES,
                            0,
                            cnt as u16,
                            (cnt * 4) as u16,
                        )
                        .await
                        {
                            self.supported_rates.clear();
                            for c in buf.chunks_exact(4) {
                                self.supported_rates
                                    .push(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
                            }
                        }
                    }
                }
            }
        }

        pub async fn set_rx_mode(&self, rx_on: bool) -> Result<(), String> {
            io::vendor_out(
                self.dev_id,
                REQ_RECEIVER_MODE,
                if rx_on { 1 } else { 0 },
                0,
                &[],
            )
            .await
        }

        pub async fn set_sample_rate(&self, requested_hz: u32) -> Result<u32, String> {
            let (idx_or_khz, actual) = if !self.supported_rates.is_empty() {
                let (best_idx, &best_sr) = self
                    .supported_rates
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, &sr)| (sr as i64 - requested_hz as i64).abs())
                    .unwrap_or((0, &self.supported_rates[0]));
                (best_idx as u16, best_sr)
            } else {
                // Airspy firmware also accepts arbitrary rate in kHz when index >= 1000
                ((requested_hz / 1000).clamp(1000, 10000) as u16, requested_hz)
            };
            let _ = io::vendor_in(self.dev_id, REQ_SET_SAMPLERATE, 0, idx_or_khz, 1).await?;
            Ok(actual)
        }

        pub async fn set_center_freq(&self, freq_hz: u64) -> Result<(), String> {
            let hz = freq_hz.clamp(24_000_000, 1_800_000_000) as u32;
            io::vendor_out(self.dev_id, REQ_SET_FREQ, 0, 0, &hz.to_le_bytes()).await
        }

        pub async fn set_gains(
            &self,
            lna_agc: bool,
            mixer_agc: bool,
            lna_gain: u8,
            mixer_gain: u8,
            vga_gain: u8,
        ) -> Result<(), String> {
            let _ = io::vendor_in(
                self.dev_id,
                REQ_SET_LNA_AGC,
                0,
                if lna_agc { 1 } else { 0 },
                1,
            )
            .await?;
            let _ = io::vendor_in(
                self.dev_id,
                REQ_SET_MIXER_AGC,
                0,
                if mixer_agc { 1 } else { 0 },
                1,
            )
            .await?;
            if !lna_agc {
                let _ = io::vendor_in(self.dev_id, REQ_SET_LNA_GAIN, 0, lna_gain.min(14) as u16, 1)
                    .await?;
            }
            if !mixer_agc {
                let _ = io::vendor_in(
                    self.dev_id,
                    REQ_SET_MIXER_GAIN,
                    0,
                    mixer_gain.min(15) as u16,
                    1,
                )
                .await?;
            }
            let _ = io::vendor_in(self.dev_id, REQ_SET_VGA_GAIN, 0, vga_gain.min(15) as u16, 1)
                .await?;
            Ok(())
        }

        pub async fn set_bias_tee(&self, enabled: bool) -> Result<(), String> {
            io::vendor_out(
                self.dev_id,
                REQ_SET_RF_BIAS,
                if enabled { 1 } else { 0 },
                0,
                &[],
            )
            .await
        }
    }
}
