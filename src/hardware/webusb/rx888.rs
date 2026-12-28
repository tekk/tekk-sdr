//! User-space WebUSB driver for the SDDC wideband direct-sampling family:
//! **RX-888**, **RX-888 MkII**, **RX-888 MkIII**, **RX-666**, **RX-999**, **BBRF103**, and **HF103**.
//!
//! Hardware architecture:
//! - **Cypress CYUSB3014 (FX3)** SuperSpeed USB 3.0 controller:
//!   - Cold boot enumerates in FX3 RAM bootloader mode (`04b4:00f3`); this driver parses and uploads
//!     `./fw/SDDC_FX3.img` via Cypress vendor command `0xA0` so it re-enumerates as `04b4:00f1`.
//! - **HF Direct Sampling (`< Fs_adc / 2`, 10 kHz – 32/64 MHz)**:
//!   - 16-bit LTC2208 real ADC samples streamed over Bulk IN, downconverted in Rust via a fast
//!     quadrature NCO + two-stage decimation filter (`Rx888RealToIqDdc`) to complex `Complex32` IQ.
//! - **VHF / UHF Mode (`>= Fs_adc / 2`, up to 1.75 GHz)**:
//!   - Onboard Rafael Micro **R828D / R820T2** (or **RDA5815** on MkIII, **ADF4351** on RX-999)
//!     tuner controlled via `TUNERINIT (0xB4)`, `TUNERTUNE (0xB5)`, and `SETARGFX3 (0xB6)`, mixing
//!     down to a `4.57 MHz` IF digitized by the LTC2208 and downconverted by `Rx888RealToIqDdc`.

use std::f32::consts::TAU;

use num_complex::Complex32;

/// Cypress FX3 bootloader (`04b4:00f3`) and active SDDC streamer (`04b4:00f1`),
/// plus `04b4:3ddc` used by custom SDDC/Web-888 firmware forks.
pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 1204, "productId": 241},
    {"vendorId": 1204, "productId": 243},
    {"vendorId": 1204, "productId": 15836}
]"#;

/// Output IQ sample rates after real-ADC-to-complex-IQ digital downconversion (`Fs_iq = Fs_adc / decimation`).
pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (2_000_000, "2.00 MS/s (32M ADC / 16)"),
    (4_000_000, "4.00 MS/s (32M ADC / 8)"),
    (8_000_000, "8.00 MS/s (32M ADC / 4)"),
    (16_000_000, "16.00 MS/s (64M ADC / 4)"),
];

pub const R828D_FREQ_HZ: u32 = 16_000_000;
pub const R828D_IF_CARRIER_HZ: f64 = 4_570_000.0;

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    matches!((vid, pid), (0x04b4, 0x00f1) | (0x04b4, 0x00f3) | (0x04b4, 0x3ddc))
}

pub fn is_fx3_bootloader(vid: u16, pid: u16) -> bool {
    (vid, pid) == (0x04b4, 0x00f3)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SddcRadioModel {
    NoRadio,
    Bbrf103,
    Hf103,
    Rx888,
    Rx888Mk2,
    Rx999,
    RxLucy,
    Rx888Mk3,
    Unknown(u8),
}

impl SddcRadioModel {
    pub fn from_code(code: u8) -> Self {
        match code {
            0x00 => Self::NoRadio,
            0x01 => Self::Bbrf103,
            0x02 => Self::Hf103,
            0x03 => Self::Rx888,
            0x04 => Self::Rx888Mk2,
            0x05 => Self::Rx999,
            0x06 => Self::RxLucy,
            0x07 => Self::Rx888Mk3,
            other => Self::Unknown(other),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::NoRadio => "SDDC FX3 Generic",
            Self::Bbrf103 => "BBRF103",
            Self::Hf103 => "HF103",
            Self::Rx888 => "RX-888 / RX-666",
            Self::Rx888Mk2 => "RX-888 MkII",
            Self::Rx999 => "RX-999",
            Self::RxLucy => "RX-Lucy",
            Self::Rx888Mk3 => "RX-888 MkIII",
            Self::Unknown(_) => "RX-888 Compatible",
        }
    }
}

/// Cypress FX3 `.img` binary section parsed from `SDDC_FX3.img`.
#[derive(Debug, Clone)]
pub struct Fx3RamSection<'a> {
    pub address: u32,
    pub data: &'a [u8],
}

/// Parses a Cypress FX3 `.img` firmware file (`'C' 'Y'` header, sequence of `(dwords, addr, data)`,
/// terminated by `dwords == 0`, followed by `(entry_address, checksum)`).
pub fn parse_fx3_ram_image(image: &[u8]) -> Result<(Vec<Fx3RamSection<'_>>, u32), String> {
    if image.len() < 16 || &image[0..2] != b"CY" {
        return Err("Invalid Cypress FX3 firmware image (missing 'CY' magic)".to_string());
    }

    let mut pos = 4usize;
    let mut sections = Vec::new();
    loop {
        if pos + 4 > image.len() {
            return Err("Truncated FX3 firmware image header".to_string());
        }
        let load_words =
            u32::from_le_bytes([image[pos], image[pos + 1], image[pos + 2], image[pos + 3]])
                as usize;
        pos += 4;

        if load_words == 0 {
            break;
        }
        if pos + 4 > image.len() {
            return Err("Truncated FX3 section address".to_string());
        }
        let address =
            u32::from_le_bytes([image[pos], image[pos + 1], image[pos + 2], image[pos + 3]]);
        pos += 4;

        let byte_len = load_words
            .checked_mul(4)
            .ok_or("FX3 section size overflow")?;
        if pos + byte_len > image.len() {
            return Err("Truncated FX3 section payload".to_string());
        }
        sections.push(Fx3RamSection {
            address,
            data: &image[pos..pos + byte_len],
        });
        pos += byte_len;
    }

    if pos + 4 > image.len() {
        return Err("Missing FX3 firmware entry address".to_string());
    }
    let entry_addr =
        u32::from_le_bytes([image[pos], image[pos + 1], image[pos + 2], image[pos + 3]]);
    Ok((sections, entry_addr))
}

/// Real-ADC-to-Complex-IQ Digital Downconverter for LTC2208 16-bit signed real samples.
///
/// Mixes real samples at `Fs_adc` (`32` or `64 MS/s`) by `exp(-j * 2*pi * f_nco / Fs_adc * n)`
/// using a drift-corrected complex rotor, then applies a 2-stage boxcar/CIC + triangular
/// compensation low-pass decimator (`÷4`, `÷8`, or `÷16`) to produce `Complex32` IQ at `Fs_iq`.
#[derive(Debug, Clone)]
pub struct Rx888RealToIqDdc {
    adc_rate_hz: u32,
    decimation: usize,
    nco_freq_hz: f64,
    osc_re: f32,
    osc_im: f32,
    step_re: f32,
    step_im: f32,
    renorm_counter: u32,
    derandomize: bool,
    acc_i1: f32,
    acc_q1: f32,
    prev_i1: f32,
    prev_q1: f32,
    decim_count: usize,
}

impl Rx888RealToIqDdc {
    pub fn new(adc_rate_hz: u32, out_iq_rate_hz: u32, nco_freq_hz: f64, derandomize: bool) -> Self {
        let decim = (adc_rate_hz / out_iq_rate_hz.max(500_000)).clamp(2, 32) as usize;
        let mut s = Self {
            adc_rate_hz: adc_rate_hz.max(1_000_000),
            decimation: decim,
            nco_freq_hz: 0.0,
            osc_re: 1.0,
            osc_im: 0.0,
            step_re: 1.0,
            step_im: 0.0,
            renorm_counter: 0,
            derandomize,
            acc_i1: 0.0,
            acc_q1: 0.0,
            prev_i1: 0.0,
            prev_q1: 0.0,
            decim_count: 0,
        };
        s.set_nco_freq(nco_freq_hz);
        s
    }

    pub fn set_derandomize(&mut self, enabled: bool) {
        self.derandomize = enabled;
    }

    pub fn set_nco_freq(&mut self, nco_freq_hz: f64) {
        self.nco_freq_hz = nco_freq_hz;
        let ratio = (nco_freq_hz / self.adc_rate_hz as f64).rem_euclid(1.0) as f32;
        let dphi = -TAU * ratio;
        self.step_re = dphi.cos();
        self.step_im = dphi.sin();
    }

    pub fn process_i16_le_bytes(&mut self, bytes: &[u8], out: &mut Vec<Complex32>) {
        let total_real = bytes.len() / 2;
        out.clear();
        out.reserve(total_real / self.decimation + 2);

        // Factor of 2.0 compensates positive-frequency analytic projection of real signal
        let norm = 2.0 / (32768.0 * self.decimation as f32);
        let rand_on = self.derandomize;

        for pair in bytes.chunks_exact(2) {
            let mut raw = i16::from_le_bytes([pair[0], pair[1]]);
            if rand_on && (raw & 1) != 0 {
                // LTC2208 RAND mode XORs bits 1..15 with bit 0
                raw ^= -2i16; // 0xFFFE
            }
            let x = raw as f32;

            self.acc_i1 += x * self.osc_re;
            self.acc_q1 += x * self.osc_im;

            let next_re = self.osc_re * self.step_re - self.osc_im * self.step_im;
            let next_im = self.osc_re * self.step_im + self.osc_im * self.step_re;
            self.osc_re = next_re;
            self.osc_im = next_im;

            self.decim_count += 1;
            if self.decim_count >= self.decimation {
                self.decim_count = 0;
                let cur_i = self.acc_i1 * norm;
                let cur_q = self.acc_q1 * norm;
                self.acc_i1 = 0.0;
                self.acc_q1 = 0.0;

                // 2-block CIC2 smoothing (`0.5 * prev + 0.5 * cur`) suppresses alias sidelobes by >26 dB
                let out_i = 0.5 * (cur_i + self.prev_i1);
                let out_q = 0.5 * (cur_q + self.prev_q1);
                self.prev_i1 = cur_i;
                self.prev_q1 = cur_q;
                out.push(Complex32::new(out_i, out_q));

                self.renorm_counter = self.renorm_counter.wrapping_add(1);
                if (self.renorm_counter & 0xff) == 0 {
                    let mag_sq = self.osc_re * self.osc_re + self.osc_im * self.osc_im;
                    if mag_sq > 0.25 {
                        let inv = mag_sq.sqrt().recip();
                        self.osc_re *= inv;
                        self.osc_im *= inv;
                    } else {
                        self.osc_re = 1.0;
                        self.osc_im = 0.0;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cypress_fx3_firmware_image_sections() {
        let mut fake_img = Vec::new();
        fake_img.extend_from_slice(b"CY\x1c\xb0");
        // Section 1: 2 dwords (8 bytes) at 0x40003000
        fake_img.extend_from_slice(&2u32.to_le_bytes());
        fake_img.extend_from_slice(&0x4000_3000u32.to_le_bytes());
        fake_img.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        // Terminator: 0 dwords
        fake_img.extend_from_slice(&0u32.to_le_bytes());
        // Entry address + checksum
        fake_img.extend_from_slice(&0x4000_3100u32.to_le_bytes());
        fake_img.extend_from_slice(&0u32.to_le_bytes());

        let (sections, entry) = parse_fx3_ram_image(&fake_img).expect("valid FX3 image");
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].address, 0x4000_3000);
        assert_eq!(sections[0].data.len(), 8);
        assert_eq!(entry, 0x4000_3100);

        let real_fw = include_bytes!("../../../web/fw/SDDC_FX3.img");
        let (real_secs, real_entry) =
            parse_fx3_ram_image(real_fw).expect("bundled SDDC_FX3.img must parse cleanly");
        assert!(!real_secs.is_empty());
        assert_ne!(real_entry, 0);
    }

    #[test]
    fn rx888_real_to_iq_ddc_downconverts_and_decimates() {
        let mut ddc = Rx888RealToIqDdc::new(32_000_000, 2_000_000, 7_100_000.0, false);
        let mut raw = Vec::with_capacity(512 * 2);
        for n in 0..512 {
            let phase = TAU * (7_100_000.0f32 / 32_000_000.0f32) * (n as f32);
            let s = (phase.cos() * 12000.0) as i16;
            raw.extend_from_slice(&s.to_le_bytes());
        }
        let mut iq = Vec::new();
        ddc.process_i16_le_bytes(&raw, &mut iq);
        assert_eq!(iq.len(), 32);
        let energy: f32 = iq.iter().skip(2).map(|c| c.norm_sqr()).sum::<f32>() / 30.0;
        assert!(energy > 0.05, "expected non-trivial downconverted tone energy, got {energy}");
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use super::{
        is_fx3_bootloader, parse_fx3_ram_image, SddcRadioModel, R828D_FREQ_HZ, R828D_IF_CARRIER_HZ,
    };
    use crate::hardware::js_bridge::{self, format_js_err};
    use crate::hardware::webusb::io;

    // SDDC_FX3 vendor commands (Interface.h)
    const CMD_CYPRESS_FX3_RAM_DL: u8 = 0xA0;
    const CMD_STARTFX3: u8 = 0xAA;
    const CMD_STOPFX3: u8 = 0xAB;
    const CMD_TESTFX3: u8 = 0xAC;
    const CMD_GPIOFX3: u8 = 0xAD;
    const CMD_STARTADC: u8 = 0xB2;
    const CMD_TUNERINIT: u8 = 0xB4;
    const CMD_TUNERTUNE: u8 = 0xB5;
    const CMD_SETARGFX3: u8 = 0xB6;
    const CMD_TUNERSTDBY: u8 = 0xB8;

    // GPIOPin bitmasks (Interface.h)
    const GPIO_DITH: u32 = 1 << 6;
    const GPIO_RANDO: u32 = 1 << 7;
    const GPIO_BIAS_HF: u32 = 1 << 8;
    const GPIO_BIAS_VHF: u32 = 1 << 9;
    const GPIO_LED_YELLOW: u32 = 1 << 10;
    const GPIO_LED_BLUE: u32 = 1 << 12;
    const GPIO_VHF_EN: u32 = 1 << 15;
    const GPIO_PGA_EN: u32 = 1 << 16;

    // SETARGFX3 ArgumentList indices
    const ARG_R82XX_ATTENUATOR: u16 = 1;
    const ARG_R82XX_VGA: u16 = 2;
    const ARG_DAT31_ATT: u16 = 10;
    const ARG_AD8340_VGA: u16 = 11;

    pub struct Rx888Usb {
        pub dev_id: u32,
        pub bulk_in_ep: u8,
        pub model: SddcRadioModel,
        pub fw_version: u16,
        pub adc_rate_hz: u32,
        pub vhf_mode: bool,
        pub gpio_mask: u32,
    }

    impl Rx888Usb {
        /// Uploads `./fw/SDDC_FX3.img` to a cold-booted `04b4:00f3` Cypress FX3 bootloader device.
        pub async fn upload_fx3_firmware(dev_id: u32) -> Result<(), String> {
            let _ = io::open_and_claim(dev_id, 1, 0, -1).await?;
            let fw_js = js_bridge::js_fetch_binary_asset("./fw/SDDC_FX3.img")
                .await
                .map_err(format_js_err)?;
            let fw_bytes = js_sys::Uint8Array::new(&fw_js).to_vec();
            let (sections, entry_addr) = parse_fx3_ram_image(&fw_bytes)?;

            for sec in sections {
                let mut offset = 0usize;
                while offset < sec.data.len() {
                    let chunk_len = (sec.data.len() - offset).min(2048);
                    let addr = sec.address.wrapping_add(offset as u32);
                    io::vendor_out(
                        dev_id,
                        CMD_CYPRESS_FX3_RAM_DL,
                        (addr & 0xffff) as u16,
                        ((addr >> 16) & 0xffff) as u16,
                        &sec.data[offset..offset + chunk_len],
                    )
                    .await?;
                    offset += chunk_len;
                }
            }

            // Trigger FX3 jump to `entry_addr` (device immediately disconnects & re-enumerates as 04b4:00f1)
            let _ = io::vendor_out(
                dev_id,
                CMD_CYPRESS_FX3_RAM_DL,
                (entry_addr & 0xffff) as u16,
                ((entry_addr >> 16) & 0xffff) as u16,
                &[],
            )
            .await;
            io::close(dev_id).await;
            Ok(())
        }

        pub async fn open(
            dev_id: u32,
            vid: u16,
            pid: u16,
            out_sample_rate_hz: u32,
        ) -> Result<Self, String> {
            if is_fx3_bootloader(vid, pid) {
                Self::upload_fx3_firmware(dev_id).await?;
                return Err(
                    "Uploaded SDDC_FX3 firmware to RX-888 RAM! Wait 1 second for USB re-enumeration, then click 'Pair USB SDR' once to authorize the active RX-888 (04b4:00f1)."
                        .to_string(),
                );
            }

            let claimed = io::open_and_claim(dev_id, 1, 0, -1).await?;
            let adc_rate_hz: u32 = if out_sample_rate_hz >= 16_000_000 {
                64_000_000
            } else {
                32_000_000
            };

            let mut model = SddcRadioModel::Rx888Mk2;
            let mut fw_version = 0x0202;
            if let Ok(info) = io::vendor_in(dev_id, CMD_TESTFX3, 0, 0, 4).await {
                if info.len() >= 3 {
                    model = SddcRadioModel::from_code(info[0]);
                    fw_version = ((info[1] as u16) << 8) | (info[2] as u16);
                }
            }

            // Initialize Si5351 ADC clock
            let _ = io::vendor_out(dev_id, CMD_STARTADC, 0, 0, &adc_rate_hz.to_le_bytes()).await;

            let gpio_mask = GPIO_LED_YELLOW | GPIO_LED_BLUE;
            let _ = io::vendor_out(dev_id, CMD_GPIOFX3, 0, 0, &gpio_mask.to_le_bytes()).await;

            Ok(Self {
                dev_id,
                bulk_in_ep: claimed.bulk_in_ep,
                model,
                fw_version,
                adc_rate_hz,
                vhf_mode: false,
                gpio_mask,
            })
        }

        pub async fn set_argument(&self, arg_index: u16, arg_value: u16) -> Result<(), String> {
            io::vendor_out(self.dev_id, CMD_SETARGFX3, arg_value, arg_index, &[0u8; 4]).await
        }

        /// Tunes either the HF direct-sampling NCO (`< adc_rate_hz / 2`) or the R828D/RDA5815
        /// VHF/UHF front-end (`>= adc_rate_hz / 2`), returning the exact NCO frequency (Hz) for `Rx888RealToIqDdc`.
        pub async fn set_center_freq(&mut self, freq_hz: u64) -> Result<f64, String> {
            let nyquist = (self.adc_rate_hz / 2) as u64;
            let want_vhf = freq_hz >= nyquist;

            if want_vhf && !self.vhf_mode {
                // Max HF attenuation while VHF path is active
                let _ = self.set_argument(ARG_DAT31_ATT, 63).await;
                self.gpio_mask |= GPIO_VHF_EN;
                let _ =
                    io::vendor_out(self.dev_id, CMD_GPIOFX3, 0, 0, &self.gpio_mask.to_le_bytes())
                        .await;
                let _ = self.set_argument(ARG_AD8340_VGA, 0x80 | 3).await;
                let _ = io::vendor_out(
                    self.dev_id,
                    CMD_TUNERINIT,
                    0,
                    0,
                    &R828D_FREQ_HZ.to_le_bytes(),
                )
                .await;
                self.vhf_mode = true;
            } else if !want_vhf && self.vhf_mode {
                let _ = io::vendor_out(self.dev_id, CMD_TUNERSTDBY, 0, 0, &[0u8; 4]).await;
                self.gpio_mask &= !GPIO_VHF_EN;
                let _ =
                    io::vendor_out(self.dev_id, CMD_GPIOFX3, 0, 0, &self.gpio_mask.to_le_bytes())
                        .await;
                self.vhf_mode = false;
            }

            if self.vhf_mode {
                let clamped = freq_hz.clamp(nyquist, 1_750_000_000);
                io::vendor_out(self.dev_id, CMD_TUNERTUNE, 0, 0, &clamped.to_le_bytes()).await?;
                Ok(R828D_IF_CARRIER_HZ)
            } else {
                Ok(freq_hz.clamp(10_000, nyquist - 1_000) as f64)
            }
        }

        pub async fn update_gains_and_gpio(
            &mut self,
            hf_att_db: f32,
            if_gain_idx: u8,
            vhf_lna_idx: u8,
            dither: bool,
            randomizer: bool,
            pga: bool,
            bias_tee: bool,
        ) -> Result<(), String> {
            let set_bit = |mask: &mut u32, bit: u32, on: bool| {
                if on {
                    *mask |= bit;
                } else {
                    *mask &= !bit;
                }
            };
            set_bit(&mut self.gpio_mask, GPIO_DITH, dither);
            set_bit(&mut self.gpio_mask, GPIO_RANDO, randomizer);
            set_bit(&mut self.gpio_mask, GPIO_PGA_EN, pga);
            set_bit(&mut self.gpio_mask, GPIO_BIAS_HF, bias_tee && !self.vhf_mode);
            set_bit(&mut self.gpio_mask, GPIO_BIAS_VHF, bias_tee && self.vhf_mode);

            let _ = io::vendor_out(self.dev_id, CMD_GPIOFX3, 0, 0, &self.gpio_mask.to_le_bytes())
                .await;

            if !self.vhf_mode {
                // DAT-31: 0..63 in 0.5 dB steps (0 = 0 dB atten, 63 = 31.5 dB atten)
                let att_code = ((hf_att_db.clamp(0.0, 31.5) * 2.0).round() as u16).min(63);
                let _ = self.set_argument(ARG_DAT31_ATT, att_code).await;

                // AD8340/AD8370 VGA code (RX888R2Radio.cpp UpdateGainIF)
                let idx = if_gain_idx.min(127);
                let vga_code = if idx > 18 {
                    0x80u16 | ((idx - 18 + 3) as u16)
                } else {
                    (idx + 1) as u16
                };
                let _ = self.set_argument(ARG_AD8340_VGA, vga_code).await;
            } else {
                let _ = self
                    .set_argument(ARG_R82XX_ATTENUATOR, vhf_lna_idx.min(28) as u16)
                    .await;
                let _ = self
                    .set_argument(ARG_R82XX_VGA, (if_gain_idx.min(15)) as u16)
                    .await;
            }
            Ok(())
        }

        pub async fn start_stream(&self) -> Result<(), String> {
            io::vendor_out(self.dev_id, CMD_STARTFX3, 0, 0, &[0u8; 4]).await
        }

        pub async fn stop_stream(&self) -> Result<(), String> {
            io::vendor_out(self.dev_id, CMD_STOPFX3, 0, 0, &[0u8; 4]).await
        }
    }
}
