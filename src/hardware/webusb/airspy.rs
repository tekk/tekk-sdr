//! User-space Airspy R2 / Airspy Mini WebUSB driver in pure Rust,
//! ported from `airspy/airspyone_host` (`libairspy`: `airspy.c`, `airspy_commands.h`,
//! and 47-tap `iqconverter_float.c` Fs/4 half-band Real-ADC-to-Complex-IQ DDC).

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 7504, "productId": 24737}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (3_000_000, "3.00 MS/s (Mini)"),
    (6_000_000, "6.00 MS/s (Mini)"),
    (2_500_000, "2.50 MS/s (R2)"),
    (10_000_000, "10.00 MS/s (R2)"),
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    (vid, pid) == (0x1d50, 0x60a1)
}

/// Exact 47-tap `iqconverter_float` Fs/4 Half-Band DDC from `libairspy` (`filters.h` & `iqconverter_float.c`),
/// converting Airspy R2 / Mini 12-bit unsigned real IF samples (at `2 * Fs_iq`) into complex I/Q at `Fs_iq`
/// with high-side R820T2/R860 LO spectral-inversion compensation (`[-x0, -0.5*x1, +x2, +0.5*x3]`).
#[derive(Debug, Clone)]
pub struct AirspyHalfbandDdc {
    /// 24 non-zero even-branch history samples (`hist_i[0]` oldest .. `hist_i[23]` newest).
    hist_i: [f32; 24],
    /// 12-sample circular delay line for odd-branch Q samples (`half_len = 24 / 2 = 12`).
    delay_q: [f32; 12],
    delay_idx: usize,
    /// Single-pole high-pass DC tracker (`SCALE = 0.01`, matching `remove_dc` in `iqconverter_float.c`).
    avg: f32,
    /// Toggles `false` (`[-x0, -0.5*x1]`) / `true` (`[+x2, +0.5*x3]`) across 2-sample pairs.
    pair_phase: bool,
    /// Preserves 4-byte (2-real-sample) alignment across arbitrary USB chunk boundaries.
    rem_bytes: [u8; 4],
    rem_len: usize,
}

impl Default for AirspyHalfbandDdc {
    fn default() -> Self {
        Self {
            hist_i: [0.0; 24],
            delay_q: [0.0; 12],
            delay_idx: 0,
            avg: 0.0,
            pair_phase: false,
            rem_bytes: [0; 4],
            rem_len: 0,
        }
    }
}

impl AirspyHalfbandDdc {
    /// First 12 symmetric non-zero even taps of `HB_KERNEL_FLOAT[47]` (`libairspy/src/filters.h`).
    const HB_EVEN_HALF: [f32; 12] = [
        -0.0009986063,
        0.0016956373,
        -0.0030544302,
        0.0050555044,
        -0.0079013192,
        0.0118733571,
        -0.0174111594,
        0.0253048174,
        -0.0372252252,
        0.0575332870,
        -0.1023274620,
        0.3170344725,
    ];

    #[inline]
    fn push_pair(&mut self, b0: u8, b1: u8, b2: u8, b3: u8) -> Complex32 {
        const SAMPLE_SCALE: f32 = 1.0 / 2048.0;
        const DC_SCALE: f32 = 0.01;

        let raw0 = (u16::from_le_bytes([b0, b1]) & 0x0fff) as f32;
        let raw1 = (u16::from_le_bytes([b2, b3]) & 0x0fff) as f32;

        // 1. Convert 12-bit offset-binary ADC codes to [-1.0, +1.0) and run libairspy IIR DC blocker
        let mut s0 = (raw0 - 2048.0) * SAMPLE_SCALE;
        s0 -= self.avg;
        self.avg += DC_SCALE * s0;

        let mut s1 = (raw1 - 2048.0) * SAMPLE_SCALE;
        s1 -= self.avg;
        self.avg += DC_SCALE * s1;

        // 2. Fs/4 translation + high-side LO inversion (`translate_fs_4` in `iqconverter_float.c`)
        let (even_i, odd_q) = if !self.pair_phase {
            (-s0, -0.5 * s1)
        } else {
            (s0, 0.5 * s1)
        };
        self.pair_phase = !self.pair_phase;

        // 3. 47-tap half-band FIR even branch (24 non-zero symmetric taps -> 12 folded multiplies)
        self.hist_i.copy_within(1..24, 0);
        self.hist_i[23] = even_i;

        let h = &self.hist_i;
        let k = &Self::HB_EVEN_HALF;
        let filt_i = k[0] * (h[0] + h[23])
            + k[1] * (h[1] + h[22])
            + k[2] * (h[2] + h[21])
            + k[3] * (h[3] + h[20])
            + k[4] * (h[4] + h[19])
            + k[5] * (h[5] + h[18])
            + k[6] * (h[6] + h[17])
            + k[7] * (h[7] + h[16])
            + k[8] * (h[8] + h[15])
            + k[9] * (h[9] + h[14])
            + k[10] * (h[10] + h[13])
            + k[11] * (h[11] + h[12]);

        // 4. Matched 12-sample odd branch delay (`delay_interleaved` in `iqconverter_float.c`)
        let filt_q = self.delay_q[self.delay_idx];
        self.delay_q[self.delay_idx] = odd_q;
        self.delay_idx += 1;
        if self.delay_idx >= 12 {
            self.delay_idx = 0;
        }

        Complex32::new(filt_i, filt_q)
    }

    pub fn process_u16_le_bytes(&mut self, bytes: &[u8], out: &mut Vec<Complex32>) {
        out.clear();
        if bytes.is_empty() {
            return;
        }
        out.reserve((self.rem_len + bytes.len()) / 4);

        let mut offset = 0usize;
        if self.rem_len > 0 {
            while self.rem_len < 4 && offset < bytes.len() {
                self.rem_bytes[self.rem_len] = bytes[offset];
                self.rem_len += 1;
                offset += 1;
            }
            if self.rem_len == 4 {
                let [b0, b1, b2, b3] = self.rem_bytes;
                out.push(self.push_pair(b0, b1, b2, b3));
                self.rem_len = 0;
            } else {
                return;
            }
        }

        let slice = &bytes[offset..];
        let mut chunks = slice.chunks_exact(4);
        for c in &mut chunks {
            out.push(self.push_pair(c[0], c[1], c[2], c[3]));
        }

        let rem = chunks.remainder();
        if !rem.is_empty() {
            self.rem_bytes[..rem.len()].copy_from_slice(rem);
            self.rem_len = rem.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn airspy_halfband_ddc_decimates_by_two_and_preserves_high_side_lo_direction() {
        let mut ddc = AirspyHalfbandDdc::default();
        // With high-side LO (f_IF = f_LO - f_RF), an RF tone at +200 kHz above center
        // appears in the real IF below Fs_adc/4: f_IF = Fs_adc/4 - 200 kHz.
        // At Fs_adc = 6.0 MS/s (Fs_iq = 3.0 MS/s), f_IF = 1.5 MHz - 0.2 MHz = 1.3 MHz.
        let fs_adc = 6_000_000.0f32;
        let f_if = 1_300_000.0f32;
        let mut raw = Vec::with_capacity(1024 * 2);
        for n in 0..1024usize {
            let v = (TAU * f_if * (n as f32) / fs_adc).cos();
            let code = ((2048.0 + 1200.0 * v).round() as i32).clamp(0, 4095) as u16;
            raw.extend_from_slice(&code.to_le_bytes());
        }

        let mut iq = Vec::new();
        // Feed across non-4-byte-aligned split to test remainder stitching too
        ddc.process_u16_le_bytes(&raw[..501], &mut iq);
        let first_len = iq.len();
        let mut second = Vec::new();
        ddc.process_u16_le_bytes(&raw[501..], &mut second);
        iq.extend_from_slice(&second);
        assert_eq!(first_len + second.len(), 512);

        // After filter settling, measure mean instantaneous phase increment -> must be positive (+200 kHz)!
        let mut sum_sin = 0.0f32;
        for w in iq[64..].windows(2) {
            let prod = w[1] * w[0].conj();
            sum_sin += prod.im;
        }
        assert!(
            sum_sin > 0.0,
            "expected positive +200 kHz baseband rotation after high-side LO compensation, got {sum_sin}"
        );
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use crate::hardware::webusb::io;

    // Exact USB vendor request opcodes from `airspyone_host/libairspy/src/airspy_commands.h`
    const REQ_RECEIVER_MODE: u8 = 1; // AIRSPY_RECEIVER_MODE
    const REQ_VERSION_STRING_READ: u8 = 10; // AIRSPY_VERSION_STRING_READ
    const REQ_SET_SAMPLERATE: u8 = 12; // AIRSPY_SET_SAMPLERATE
    const REQ_SET_FREQ: u8 = 13; // AIRSPY_SET_FREQ
    const REQ_SET_LNA_GAIN: u8 = 14; // AIRSPY_SET_LNA_GAIN
    const REQ_SET_MIXER_GAIN: u8 = 15; // AIRSPY_SET_MIXER_GAIN
    const REQ_SET_VGA_GAIN: u8 = 16; // AIRSPY_SET_VGA_GAIN
    const REQ_SET_LNA_AGC: u8 = 17; // AIRSPY_SET_LNA_AGC
    const REQ_SET_MIXER_AGC: u8 = 18; // AIRSPY_SET_MIXER_AGC
    const REQ_GPIO_WRITE: u8 = 21; // AIRSPY_GPIO_WRITE
    const REQ_GET_SAMPLERATES: u8 = 25; // AIRSPY_GET_SAMPLERATES
    const REQ_SET_PACKING: u8 = 26; // AIRSPY_SET_PACKING

    // `airspy_set_rf_bias`: GPIO_PORT1 (1), GPIO_PIN13 (13) -> (port << 5) | pin
    const BIAS_TEE_PORT_PIN: u16 = (1 << 5) | 13;

    pub struct AirspyUsb {
        pub dev_id: u32,
        pub bulk_in_ep: u8,
        pub supported_rates: Vec<u32>,
        pub fw_version: String,
    }

    impl AirspyUsb {
        pub async fn open(dev_id: u32) -> Result<Self, String> {
            let claimed = io::open_and_claim(dev_id, 1, 0, -1).await?;
            let mut s = Self {
                dev_id,
                bulk_in_ep: claimed.bulk_in_ep,
                supported_rates: Vec::new(),
                fw_version: String::new(),
            };

            // Ensure receiver DMA is idle before querying capabilities & setting packing
            let _ = s.set_rx_mode(false).await;
            s.read_version_string().await;
            s.query_samplerates().await;
            // Disable 12-bit bit-packing so samples arrive as clean 16-bit LE words
            let _ = io::vendor_in(dev_id, REQ_SET_PACKING, 0, 0, 1).await;
            Ok(s)
        }

        async fn read_version_string(&mut self) {
            if let Ok(bytes) = io::vendor_in(self.dev_id, REQ_VERSION_STRING_READ, 0, 0, 128).await
            {
                let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                let txt = String::from_utf8_lossy(&bytes[..end]).trim().to_string();
                if !txt.is_empty() {
                    self.fw_version = txt;
                }
            }
        }

        async fn query_samplerates(&mut self) {
            if let Ok(cnt_bytes) = io::vendor_in(self.dev_id, REQ_GET_SAMPLERATES, 0, 0, 4).await {
                if cnt_bytes.len() >= 4 {
                    let cnt = u32::from_le_bytes([
                        cnt_bytes[0],
                        cnt_bytes[1],
                        cnt_bytes[2],
                        cnt_bytes[3],
                    ]);
                    if (1..=32).contains(&cnt) {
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
                                let rate = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                                if rate >= 100_000 {
                                    self.supported_rates.push(rate);
                                }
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

        /// Starts streaming following `airspy_start_rx` (`RECEIVER_MODE_OFF` -> `clear_halt` -> `RECEIVER_MODE_RX`).
        pub async fn start_rx(&self) -> Result<(), String> {
            self.set_rx_mode(false).await?;
            io::clear_halt_in(self.dev_id, self.bulk_in_ep).await;
            self.set_rx_mode(true).await
        }

        pub async fn set_sample_rate(&self, requested_hz: u32) -> Result<u32, String> {
            let (idx_or_khz, actual) = if !self.supported_rates.is_empty() {
                let (best_idx, &best_sr) = self
                    .supported_rates
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, &sr)| sr.abs_diff(requested_hz))
                    .unwrap_or((0, &self.supported_rates[0]));
                (best_idx as u16, best_sr)
            } else if requested_hz == 10_000_000 {
                (0u16, 10_000_000)
            } else if requested_hz == 2_500_000 {
                (1u16, 2_500_000)
            } else {
                // `airspy_set_samplerate`: raw ADC rate in kHz = (2 * Fs_iq) / 1000
                let adc_khz = ((requested_hz.saturating_mul(2)) / 1000).clamp(1000, 20_000);
                (adc_khz as u16, requested_hz)
            };

            io::clear_halt_in(self.dev_id, self.bulk_in_ep).await;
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
                REQ_GPIO_WRITE,
                if enabled { 1 } else { 0 },
                BIAS_TEE_PORT_PIN,
                &[],
            )
            .await
        }
    }
}
