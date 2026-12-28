//! User-space WebUSB driver for **Airspy HF+**, **Airspy HF+ Dual Port**, and
//! **Airspy HF+ Discovery** (`03eb:800c`).
//!
//! Implements `libairspyhf` vendor control commands (`airspyhf_commands.h`):
//! - Queries dynamic device sample rates (`912 kS/s`, `768 kS/s`, `650 kS/s`, `384 kS/s`, `192 kS/s`)
//!   and Low-IF / Zero-IF architectures.
//! - Reads factory flash calibration (`0xA5CA71B0`: PPB + VCTCXO + front-end options).
//! - Tunes via 4-byte **big-endian kHz** `AIRSPYHF_SET_FREQ (2)`, queries `AIRSPYHF_GET_FREQ_DELTA (16)`,
//!   and applies sub-kHz complex NCO fine tuning in Rust for 1 Hz VFO precision.
//! - Unpacks `airspyhf_complex_int16_t` (`int16_t im` followed by `int16_t re`).

use std::f32::consts::TAU;

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 1003, "productId": 32780}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (912_000, "912 kS/s (Discovery)"),
    (768_000, "768 kS/s (HF+ / Discovery)"),
    (650_000, "650 kS/s"),
    (384_000, "384 kS/s"),
    (256_000, "256 kS/s"),
    (192_000, "192 kS/s"),
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    (vid, pid) == (0x03eb, 0x800c)
}

/// Sub-kHz fine NCO & `(im, re)` 16-bit signed unpacker matching `libairspyhf`.
#[derive(Debug, Clone)]
pub struct AirspyHfIqConverter {
    osc_re: f32,
    osc_im: f32,
    step_re: f32,
    step_im: f32,
    filter_gain: f32,
    renorm_cnt: u32,
}

impl Default for AirspyHfIqConverter {
    fn default() -> Self {
        Self {
            osc_re: 1.0,
            osc_im: 0.0,
            step_re: 1.0,
            step_im: 0.0,
            filter_gain: 1.0,
            renorm_cnt: 0,
        }
    }
}

impl AirspyHfIqConverter {
    pub fn set_fine_shift(&mut self, shift_hz: f64, sample_rate_hz: u32, filter_gain: f32) {
        let sr = sample_rate_hz.max(48_000) as f64;
        let dphi = (-TAU as f64 * (shift_hz / sr)) as f32;
        self.step_re = dphi.cos();
        self.step_im = dphi.sin();
        self.filter_gain = filter_gain;
    }

    /// Unpacks `airspyhf_complex_int16_t` (`im: i16` LE at `[0..2]`, `re: i16` LE at `[2..4]`).
    pub fn convert_im_re_i16(&mut self, bytes: &[u8], out: &mut Vec<Complex32>) {
        out.clear();
        out.reserve(bytes.len() / 4);
        let scale = self.filter_gain / 32768.0f32;

        for q in bytes.chunks_exact(4) {
            let im_raw = i16::from_le_bytes([q[0], q[1]]) as f32 * scale;
            let re_raw = i16::from_le_bytes([q[2], q[3]]) as f32 * scale;

            let rot_re = re_raw * self.osc_re - im_raw * self.osc_im;
            let rot_im = re_raw * self.osc_im + im_raw * self.osc_re;
            out.push(Complex32::new(rot_re, rot_im));

            let n_re = self.osc_re * self.step_re - self.osc_im * self.step_im;
            let n_im = self.osc_re * self.step_im + self.osc_im * self.step_re;
            self.osc_re = n_re;
            self.osc_im = n_im;
        }

        self.renorm_cnt = self.renorm_cnt.wrapping_add(1);
        if (self.renorm_cnt & 0x3f) == 0 {
            let m2 = self.osc_re * self.osc_re + self.osc_im * self.osc_im;
            if m2 > 0.25 {
                let inv = m2.sqrt().recip();
                self.osc_re *= inv;
                self.osc_im *= inv;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn airspyhf_unpacks_im_first_then_re() {
        let mut conv = AirspyHfIqConverter::default();
        conv.set_fine_shift(0.0, 768_000, 1.0);
        let mut pkt = Vec::new();
        // im = -8192, re = +16384
        pkt.extend_from_slice(&(-8192i16).to_le_bytes());
        pkt.extend_from_slice(&(16384i16).to_le_bytes());

        let mut iq = Vec::new();
        conv.convert_im_re_i16(&pkt, &mut iq);
        assert_eq!(iq.len(), 1);
        assert!((iq[0].re - 0.5).abs() < 1e-4);
        assert!((iq[0].im + 0.25).abs() < 1e-4);
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use crate::hardware::webusb::io;

    const CMD_RECEIVER_MODE: u8 = 1;
    const CMD_SET_FREQ: u8 = 2;
    const CMD_GET_SAMPLERATES: u8 = 3;
    const CMD_SET_SAMPLERATE: u8 = 4;
    const CMD_CONFIG_READ: u8 = 5;
    const CMD_GET_VERSION_STRING: u8 = 9;
    const CMD_SET_AGC: u8 = 10;
    const CMD_SET_AGC_THRESHOLD: u8 = 11;
    const CMD_SET_ATT: u8 = 12;
    const CMD_SET_LNA: u8 = 13;
    const CMD_GET_SAMPLERATE_ARCHITECTURES: u8 = 14;
    const CMD_GET_FILTER_GAIN: u8 = 15;
    const CMD_GET_FREQ_DELTA: u8 = 16;
    const CMD_SET_VCTCXO_CALIBRATION: u8 = 17;
    const CMD_SET_FRONTEND_OPTIONS: u8 = 18;
    const CMD_SET_BIAS_TEE: u8 = 22;

    const CALIBRATION_MAGIC: u32 = 0xA5CA_71B0;
    const DEFAULT_IF_SHIFT_HZ: f64 = 5_000.0;

    pub struct AirspyHfUsb {
        pub dev_id: u32,
        pub bulk_in_ep: u8,
        pub version: String,
        pub supported_rates: Vec<u32>,
        pub architectures: Vec<u8>,
        pub current_rate_hz: u32,
        pub is_low_if: bool,
        pub filter_gain: f32,
        pub calibration_ppb: i32,
    }

    impl AirspyHfUsb {
        pub async fn open(dev_id: u32) -> Result<Self, String> {
            let claimed = io::open_and_claim(dev_id, 1, 0, -1).await?;
            let mut s = Self {
                dev_id,
                bulk_in_ep: if claimed.bulk_in_ep > 0 { claimed.bulk_in_ep } else { 1 },
                version: "Airspy HF+".to_string(),
                supported_rates: Vec::new(),
                architectures: Vec::new(),
                current_rate_hz: 768_000,
                is_low_if: false,
                filter_gain: 1.0,
                calibration_ppb: 0,
            };

            if let Ok(ver_bytes) = io::vendor_in(dev_id, CMD_GET_VERSION_STRING, 0, 0, 64).await {
                let nul = ver_bytes.iter().position(|&b| b == 0).unwrap_or(ver_bytes.len());
                let txt = String::from_utf8_lossy(&ver_bytes[..nul]).trim().to_string();
                if !txt.is_empty() {
                    s.version = txt;
                }
            }

            // Read factory calibration flash block (256 bytes)
            if let Ok(cfg) = io::vendor_in(dev_id, CMD_CONFIG_READ, 0, 0, 256).await {
                if cfg.len() >= 16 {
                    let magic = u32::from_le_bytes([cfg[0], cfg[1], cfg[2], cfg[3]]);
                    if magic == CALIBRATION_MAGIC {
                        s.calibration_ppb = i32::from_le_bytes([cfg[4], cfg[5], cfg[6], cfg[7]]);
                        let vctcxo = i32::from_le_bytes([cfg[8], cfg[9], cfg[10], cfg[11]]) as u16;
                        let fe_opts = u32::from_le_bytes([cfg[12], cfg[13], cfg[14], cfg[15]]);
                        let _ = io::vendor_out(dev_id, CMD_SET_VCTCXO_CALIBRATION, vctcxo, 0, &[]).await;
                        let _ = io::vendor_out(
                            dev_id,
                            CMD_SET_FRONTEND_OPTIONS,
                            (fe_opts & 0xffff) as u16,
                            ((fe_opts >> 16) & 0xffff) as u16,
                            &[],
                        )
                        .await;
                    }
                }
            }

            s.query_samplerates().await;
            Ok(s)
        }

        async fn query_samplerates(&mut self) {
            if let Ok(cnt_b) = io::vendor_in(self.dev_id, CMD_GET_SAMPLERATES, 0, 0, 4).await {
                if cnt_b.len() == 4 {
                    let cnt = u32::from_le_bytes([cnt_b[0], cnt_b[1], cnt_b[2], cnt_b[3]]).min(16);
                    if cnt > 0 {
                        if let Ok(buf) = io::vendor_in(
                            self.dev_id,
                            CMD_GET_SAMPLERATES,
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
                        if let Ok(arch) = io::vendor_in(
                            self.dev_id,
                            CMD_GET_SAMPLERATE_ARCHITECTURES,
                            0,
                            cnt as u16,
                            cnt as u16,
                        )
                        .await
                        {
                            self.architectures = arch;
                        }
                    }
                }
            }
        }

        pub async fn set_rx_mode(&self, on: bool) -> Result<(), String> {
            io::vendor_out(
                self.dev_id,
                CMD_RECEIVER_MODE,
                if on { 1 } else { 0 },
                0,
                &[],
            )
            .await
        }

        pub async fn set_sample_rate(&mut self, requested_hz: u32) -> Result<u32, String> {
            let (idx, actual) = if !self.supported_rates.is_empty() {
                let (best_i, &best_sr) = self
                    .supported_rates
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, &sr)| (sr as i64 - requested_hz as i64).abs())
                    .unwrap_or((0, &self.supported_rates[0]));
                (best_i, best_sr)
            } else {
                (0, 768_000)
            };

            self.current_rate_hz = actual;
            self.is_low_if = self.architectures.get(idx).copied().unwrap_or(0) != 0;

            io::vendor_out(self.dev_id, CMD_SET_SAMPLERATE, 0, idx as u16, &[]).await?;

            if let Ok(g) = io::vendor_in(self.dev_id, CMD_GET_FILTER_GAIN, 0, 0, 1).await {
                if let Some(&gb) = g.first() {
                    self.filter_gain = 10.0f32.powf((gb as f32) * -0.05);
                }
            }
            Ok(actual)
        }

        /// Tunes the synthesizer in kHz (big-endian u32) and returns the sub-kHz fine shift (Hz).
        pub async fn set_center_freq(&self, freq_hz: u64) -> Result<f64, String> {
            let if_shift = if !self.is_low_if { DEFAULT_IF_SHIFT_HZ } else { 0.0 };
            let adj_hz = (freq_hz as f64) * (1.0e9 + self.calibration_ppb as f64) * 1.0e-9;
            let lo_min_khz: u32 = if self.is_low_if { 84 } else { 180 };
            let freq_khz = lo_min_khz.max(((adj_hz + if_shift) * 1e-3).round() as u32);

            io::vendor_out(self.dev_id, CMD_SET_FREQ, 0, 0, &freq_khz.to_be_bytes()).await?;

            let mut freq_delta_hz = 0.0;
            if let Ok(b) = io::vendor_in(self.dev_id, CMD_GET_FREQ_DELTA, 0, 0, 4).await {
                if b.len() == 4 {
                    let num = ((b[3] as i8 as i32) << 16) | ((b[2] as i32) << 8) | (b[1] as i32);
                    let denom = (1u32 << (b[0].min(24))) as f64;
                    freq_delta_hz = (num as f64) * 1e3 / denom;
                }
            }

            Ok(adj_hz - (freq_khz as f64) * 1e3 + freq_delta_hz)
        }

        pub async fn set_gains(
            &self,
            hf_agc: bool,
            agc_high_thresh: bool,
            hf_lna_preamp: bool,
            hf_att_db: u8,
            bias_tee: bool,
        ) -> Result<(), String> {
            let _ = io::vendor_out(self.dev_id, CMD_SET_AGC, if hf_agc { 1 } else { 0 }, 0, &[]).await;
            let _ = io::vendor_out(
                self.dev_id,
                CMD_SET_AGC_THRESHOLD,
                if agc_high_thresh { 1 } else { 0 },
                0,
                &[],
            )
            .await;
            let _ = io::vendor_out(
                self.dev_id,
                CMD_SET_LNA,
                if hf_lna_preamp { 1 } else { 0 },
                0,
                &[],
            )
            .await;
            if !hf_agc {
                let att_idx = (hf_att_db.min(48) / 6) as u16;
                let _ = io::vendor_out(self.dev_id, CMD_SET_ATT, att_idx, 0, &[]).await;
            }
            let _ = io::vendor_out(
                self.dev_id,
                CMD_SET_BIAS_TEE,
                if bias_tee { 1 } else { 0 },
                0,
                &[],
            )
            .await;
            Ok(())
        }
    }
}
