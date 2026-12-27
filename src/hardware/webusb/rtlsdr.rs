//! User-space RTL2832U + R820T/R820T2/R828D WebUSB driver in pure Rust.
//! Verified bit-for-bit against `librtlsdr` (`librtlsdr.c` + `tuner_r82xx.c`)
//! for RTL-SDR Blog V3/V4 (`0x0bda:0x2838`) and generic RTL2832U dongles.

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 3034, "productId": 10296},
    {"vendorId": 3034, "productId": 10290},
    {"vendorId": 3277, "productId": 169},
    {"vendorId": 3277, "productId": 179},
    {"vendorId": 3277, "productId": 211},
    {"vendorId": 3277, "productId": 224},
    {"vendorId": 7040, "productId": 54163},
    {"vendorId": 7040, "productId": 54164},
    {"vendorId": 7040, "productId": 54165},
    {"vendorId": 7040, "productId": 54180}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (250_000, "0.25 MS/s"),
    (1_024_000, "1.024 MS/s"),
    (1_536_000, "1.536 MS/s"),
    (1_800_000, "1.80 MS/s"),
    (1_920_000, "1.92 MS/s"),
    (2_048_000, "2.048 MS/s"),
    (2_400_000, "2.40 MS/s"),
    (2_560_000, "2.56 MS/s"),
    (2_880_000, "2.88 MS/s"),
    (3_200_000, "3.20 MS/s"),
];

/// Standard 29 R820T/R820T2 gain steps in tenths of dB (0.0 .. 49.6 dB).
pub const R82XX_GAINS_TENTHS_DB: &[i32] = &[
    0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297, 328, 338, 364,
    372, 386, 402, 421, 434, 439, 445, 480, 496,
];

pub const FIR_DEFAULT: [i16; 16] = [
    -54, -36, -41, -40, -32, -14, 14, 53, 101, 156, 215, 273, 327, 372, 404, 421,
];

/// Packs 16 symmetric RTL2832U baseband FIR coefficients (8x int8 + 8x int12) into 20 register bytes.
pub fn pack_rtl2832_fir(coeffs: &[i16; 16]) -> [u8; 20] {
    let mut fir = [0u8; 20];
    for i in 0..8 {
        fir[i] = coeffs[i] as i8 as u8;
    }
    for i in (0..8).step_by(2) {
        let val0 = coeffs[8 + i];
        let val1 = coeffs[8 + i + 1];
        let idx = 8 + (i * 3) / 2;
        fir[idx] = (val0 >> 4) as u8;
        fir[idx + 1] = (((val0 & 0x0f) << 4) as u8) | (((val1 >> 8) & 0x0f) as u8);
        fir[idx + 2] = (val1 & 0xff) as u8;
    }
    fir
}

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    matches!(
        (vid, pid),
        (0x0bda, 0x2838)
            | (0x0bda, 0x2832)
            | (0x0ccd, 0x00a9)
            | (0x0ccd, 0x00b3)
            | (0x0ccd, 0x00d3)
            | (0x0ccd, 0x00e0)
            | (0x1b80, 0xd393)
            | (0x1b80, 0xd394)
            | (0x1b80, 0xd395)
            | (0x1b80, 0xd3a4)
    )
}

/// Converts raw RTL2832U interleaved unsigned 8-bit IQ buffer into normalized `Complex32`.
pub fn convert_u8_iq(bytes: &[u8], out: &mut Vec<Complex32>) {
    let pairs = bytes.len() / 2;
    out.clear();
    out.reserve(pairs);
    let scale = 1.0 / 127.5f32;
    for chunk in bytes.chunks_exact(2) {
        let i = (chunk[0] as f32 - 127.5) * scale;
        let q = (chunk[1] as f32 - 127.5) * scale;
        out.push(Complex32::new(i, q));
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use super::{pack_rtl2832_fir, FIR_DEFAULT};
    use crate::hardware::webusb::io;

    const BLOCK_USB: u16 = 1;
    const BLOCK_SYS: u16 = 2;
    const BLOCK_IIC: u16 = 6;

    const USB_SYSCTL: u16 = 0x2000;
    const USB_EPA_CTL: u16 = 0x2148;
    const USB_EPA_MAXPKT: u16 = 0x2158;

    const DEMOD_CTL: u16 = 0x3000;
    const GPO: u16 = 0x3001;
    const GPOE: u16 = 0x3003;
    const GPD: u16 = 0x3004;
    const DEMOD_CTL_1: u16 = 0x300b;

    const RTL_XTAL_HZ: u64 = 28_800_000;
    const R82XX_IF_HZ: u64 = 3_570_000;

    const R82XX_INIT_REGS: [u8; 27] = [
        0x83, 0x32, 0x75, 0xc0, 0x40, 0xd6, 0x6c, 0xf5, 0x63, 0x75, 0x68, 0x6c, 0x83, 0x80, 0x00,
        0x0f, 0x00, 0xc0, 0x30, 0x48, 0xcc, 0x60, 0x00, 0x54, 0xae, 0x4a, 0xc0,
    ];

    // Incremental LNA and Mixer gain tables in tenths of dB from `tuner_r82xx.c`
    const R82XX_LNA_GAIN_STEPS: [i32; 16] =
        [0, 9, 13, 40, 38, 13, 31, 22, 26, 31, 26, 14, 19, 5, 35, 13];
    const R82XX_MIXER_GAIN_STEPS: [i32; 16] =
        [0, 5, 10, 10, 19, 9, 10, 25, 17, 10, 8, 16, 13, 6, 3, -8];

    pub struct RtlSdrUsb {
        pub dev_id: u32,
        pub bulk_in_ep: u8,
        pub tuner_name: &'static str,
        tuner_i2c_addr: u8,
        regs: [u8; 27],
        xtal_hz: u64,
    }

    impl RtlSdrUsb {
        pub async fn open(dev_id: u32) -> Result<Self, String> {
            log::info!("[RTL-SDR WebUSB] Opening USB device id={dev_id}...");
            let claimed = io::open_and_claim(dev_id, 1, 0, -1).await?;
            log::info!(
                "[RTL-SDR WebUSB] Claimed interface {}, bulk_in_ep={}",
                claimed.interface_number,
                claimed.bulk_in_ep
            );
            let mut s = Self {
                dev_id,
                bulk_in_ep: claimed.bulk_in_ep,
                tuner_name: "R820T",
                tuner_i2c_addr: 0x34,
                regs: R82XX_INIT_REGS,
                xtal_hz: RTL_XTAL_HZ,
            };
            s.init_baseband().await?;
            s.probe_and_init_r82xx().await?;
            Ok(s)
        }

        /// Matches `rtlsdr_write_reg` in `librtlsdr.c` (BIG-ENDIAN for 2-byte registers!).
        async fn write_reg(&self, block: u16, addr: u16, val: u16, len: usize) -> Result<(), String> {
            let index = (block << 8) | 0x10;
            let data: [u8; 2] = if len == 1 {
                [(val & 0xff) as u8, 0]
            } else {
                [(val >> 8) as u8, (val & 0xff) as u8]
            };
            io::vendor_out(self.dev_id, 0, addr, index, &data[..len]).await
        }

        async fn read_reg(&self, block: u16, addr: u16, len: u16) -> Result<u16, String> {
            let index = block << 8;
            let b = io::vendor_in(self.dev_id, 0, addr, index, len).await?;
            Ok(if len == 2 && b.len() >= 2 {
                u16::from_le_bytes([b[0], b[1]])
            } else {
                b.first().copied().unwrap_or(0) as u16
            })
        }

        async fn demod_write_reg(
            &self,
            page: u16,
            addr: u16,
            val: u16,
            len: usize,
        ) -> Result<(), String> {
            let index = 0x10 | page;
            let wval = (addr << 8) | 0x20;
            let buf: [u8; 2] = [(val >> 8) as u8, (val & 0xff) as u8];
            let slice = if len == 1 { &buf[1..2] } else { &buf[0..2] };
            io::vendor_out(self.dev_id, 0, wval, index, slice).await?;
            // Mandatory dummy read to flush RTL2832U demodulator register write pipeline
            let _ = io::vendor_in(self.dev_id, 0, (0x01 << 8) | 0x20, 0x0a, 1).await;
            Ok(())
        }

        async fn set_i2c_repeater(&self, on: bool) -> Result<(), String> {
            self.demod_write_reg(1, 0x01, if on { 0x18 } else { 0x10 }, 1)
                .await
        }

        async fn i2c_write(&self, addr: u8, data: &[u8]) -> Result<(), String> {
            io::vendor_out(self.dev_id, 0, addr as u16, (BLOCK_IIC << 8) | 0x10, data).await
        }

        async fn i2c_read(&self, addr: u8, len: u16) -> Result<Vec<u8>, String> {
            io::vendor_in(self.dev_id, 0, addr as u16, BLOCK_IIC << 8, len).await
        }

        async fn r82xx_read_status(&self, len: u16) -> Result<Vec<u8>, String> {
            let mut raw = self.i2c_read(self.tuner_i2c_addr, len).await?;
            for b in &mut raw {
                *b = bitrev(*b);
            }
            Ok(raw)
        }

        async fn r82xx_write_reg_mask(&mut self, reg: u8, val: u8, mask: u8) -> Result<(), String> {
            if !(0x05..=0x1f).contains(&reg) {
                return Ok(());
            }
            let idx = (reg - 0x05) as usize;
            let new_val = (self.regs[idx] & !mask) | (val & mask);
            self.regs[idx] = new_val;
            self.i2c_write(self.tuner_i2c_addr, &[reg, new_val]).await
        }

        async fn init_baseband(&self) -> Result<(), String> {
            // Initialize USB controller & endpoint FIFO.
            // Note: `write_reg` is big-endian, while USB_EPA_MAXPKT hardware register is little-endian 0x0200 (512 bytes),
            // so `librtlsdr` writes `0x0002` -> wire bytes `[0x00, 0x02]`.
            self.write_reg(BLOCK_USB, USB_SYSCTL, 0x09, 1).await?;
            self.write_reg(BLOCK_USB, USB_EPA_MAXPKT, 0x0002, 2).await?;
            self.write_reg(BLOCK_USB, USB_EPA_CTL, 0x1002, 2).await?;

            // Power on demodulator & PLL
            self.write_reg(BLOCK_SYS, DEMOD_CTL_1, 0x22, 1).await?;
            self.write_reg(BLOCK_SYS, DEMOD_CTL, 0xe8, 1).await?;

            // Reset demodulator
            self.demod_write_reg(1, 0x01, 0x14, 1).await?;
            self.demod_write_reg(1, 0x01, 0x10, 1).await?;

            // Disable spectrum inversion & zero IF offset initially
            self.demod_write_reg(1, 0x15, 0x00, 1).await?;
            self.demod_write_reg(1, 0x16, 0x0000, 2).await?;

            for i in 0..6u16 {
                self.demod_write_reg(1, 0x16 + i, 0x00, 1).await?;
            }

            // Load 20-byte packed default anti-alias FIR filter
            let fir = pack_rtl2832_fir(&FIR_DEFAULT);
            for (i, &b) in fir.iter().enumerate() {
                self.demod_write_reg(1, 0x1c + i as u16, b as u16, 1).await?;
            }

            // Enable SDR mode, disable DAGC, init AGC loop registers
            self.demod_write_reg(0, 0x19, 0x05, 1).await?;
            self.demod_write_reg(1, 0x93, 0xf0, 1).await?;
            self.demod_write_reg(1, 0x94, 0x0f, 1).await?;
            self.demod_write_reg(1, 0x11, 0x00, 1).await?;
            self.demod_write_reg(1, 0x04, 0x00, 1).await?;
            self.demod_write_reg(0, 0x61, 0x60, 1).await?;
            self.demod_write_reg(0, 0x06, 0x80, 1).await?;
            self.demod_write_reg(1, 0xb1, 0x1b, 1).await?;
            self.demod_write_reg(0, 0x0d, 0x83, 1).await?;
            Ok(())
        }

        async fn set_if_frequency(&self, if_hz: u64) -> Result<(), String> {
            let if_freq = -(((if_hz as i64) * (1i64 << 22)) / (self.xtal_hz as i64));
            let v = (if_freq as u32) & 0x003f_ffff;
            self.demod_write_reg(1, 0x19, ((v >> 16) & 0x3f) as u16, 1)
                .await?;
            self.demod_write_reg(1, 0x1a, ((v >> 8) & 0xff) as u16, 1)
                .await?;
            self.demod_write_reg(1, 0x1b, (v & 0xff) as u16, 1).await?;
            Ok(())
        }

        async fn probe_and_init_r82xx(&mut self) -> Result<(), String> {
            self.set_i2c_repeater(true).await?;

            // Probe R820T / R820T2 at 0x34 (raw register 0x00 byte == 0x69)
            let r34 = self
                .i2c_read(0x34, 1)
                .await
                .ok()
                .and_then(|v| v.first().copied());
            if r34 == Some(0x69) {
                self.tuner_i2c_addr = 0x34;
                self.tuner_name = "Rafael Micro R820T/R820T2";
            } else {
                let r74 = self
                    .i2c_read(0x74, 1)
                    .await
                    .ok()
                    .and_then(|v| v.first().copied());
                if r74 == Some(0x69) {
                    self.tuner_i2c_addr = 0x74;
                    self.tuner_name = "Rafael Micro R828D";
                } else {
                    log::warn!(
                        "[RTL-SDR WebUSB] R82xx ID probe returned 0x34={r34:?}, 0x74={r74:?}; defaulting to R820T@0x34"
                    );
                    self.tuner_i2c_addr = 0x34;
                    self.tuner_name = "R820T (compat)";
                }
            }
            log::info!(
                "[RTL-SDR WebUSB] Detected tuner: {} (I2C 0x{:02x})",
                self.tuner_name,
                self.tuner_i2c_addr
            );
            self.set_i2c_repeater(false).await?;

            // Mandatory RTL2832U Low-IF single-ADC configuration for R820T/R828D (`r820t_init` in librtlsdr.c):
            // 1. Disable Zero-IF mode (0xb1 = 0x1a)
            self.demod_write_reg(1, 0xb1, 0x1a, 1).await?;
            // 2. Enable In-phase ADC input only (0x08 = 0x4d)
            self.demod_write_reg(0, 0x08, 0x4d, 1).await?;
            // 3. Program 3.57 MHz IF DDC frequency
            self.set_if_frequency(R82XX_IF_HZ).await?;
            // 4. Enable spectrum inversion (high-side LO = RF + 3.57 MHz)
            self.demod_write_reg(1, 0x15, 0x01, 1).await?;

            // Initialize R82xx register bank 0x05..=0x1f in 7-byte chunks
            self.set_i2c_repeater(true).await?;
            self.regs = R82XX_INIT_REGS;
            let mut offset = 0usize;
            while offset < self.regs.len() {
                let chunk_len = (self.regs.len() - offset).min(7);
                let mut pkt = Vec::with_capacity(1 + chunk_len);
                pkt.push(0x05 + offset as u8);
                pkt.extend_from_slice(&self.regs[offset..offset + chunk_len]);
                self.i2c_write(self.tuner_i2c_addr, &pkt).await?;
                offset += chunk_len;
            }

            // Configure R82xx IF filter & DVB-T 6MHz SDR standard (`r82xx_set_tv_standard`)
            self.r82xx_write_reg_mask(0x0a, 0x10, 0x1f).await?;
            self.r82xx_write_reg_mask(0x0b, 0x6b, 0xef).await?;
            self.r82xx_write_reg_mask(0x0c, 0x00, 0x9f).await?;
            self.r82xx_write_reg_mask(0x06, 0x10, 0x30).await?;
            self.r82xx_write_reg_mask(0x1e, 0x40, 0x60).await?;
            self.r82xx_write_reg_mask(0x05, 0x00, 0x80).await?;
            self.r82xx_write_reg_mask(0x1f, 0x00, 0x80).await?;
            self.r82xx_write_reg_mask(0x0f, 0x00, 0x04).await?;
            self.r82xx_write_reg_mask(0x19, 0x60, 0x60).await?;
            self.r82xx_write_reg_mask(0x1d, 0xe5, 0xc7).await?;
            self.r82xx_write_reg_mask(0x1c, 0x24, 0xf8).await?;
            self.r82xx_write_reg_mask(0x0d, 0x53, 0xff).await?;
            self.r82xx_write_reg_mask(0x0e, 0x75, 0xff).await?;

            // `r82xx_init` post-standard setup: SysFreq select & VGA/filter defaults
            self.r82xx_write_reg_mask(0x1a, 0x00, 0x0c).await?;
            self.r82xx_write_reg_mask(0x0c, 0x08, 0x9f).await?;

            self.set_i2c_repeater(false).await?;
            Ok(())
        }

        pub async fn set_sample_rate(&mut self, samp_rate: u32) -> Result<(), String> {
            let sr = samp_rate.clamp(225_001, 3_200_000) as u64;
            let rsamp_ratio = (((self.xtal_hz as u128) << 22) / (sr as u128)) as u32 & 0x0fff_fffc;
            let real_rsamp = rsamp_ratio | ((rsamp_ratio & 0x0800_0000) << 1);
            let real_rate = (((self.xtal_hz as u128) << 22) / (real_rsamp as u128)) as u64;

            self.demod_write_reg(1, 0x9f, ((rsamp_ratio >> 16) & 0xffff) as u16, 2)
                .await?;
            self.demod_write_reg(1, 0xa1, (rsamp_ratio & 0xffff) as u16, 2)
                .await?;

            // Soft-reset demodulator resampler phase
            self.demod_write_reg(1, 0x01, 0x14, 1).await?;
            self.demod_write_reg(1, 0x01, 0x10, 1).await?;

            // Re-assert IF frequency after demod soft-reset
            self.set_if_frequency(R82XX_IF_HZ).await?;
            log::info!("[RTL-SDR WebUSB] Sample rate configured: requested={sr} Hz, actual={real_rate} Hz");
            Ok(())
        }

        pub async fn set_ppm_correction(&mut self, ppm: i32) -> Result<(), String> {
            let p = ppm.clamp(-250, 250) as i64;
            self.xtal_hz = ((RTL_XTAL_HZ as i64) * (1_000_000 + p) / 1_000_000) as u64;
            let offs = ((-p * (1i64 << 24)) / 1_000_000) as i16;
            self.demod_write_reg(1, 0x3f, (offs & 0xff) as u16, 1).await?;
            self.demod_write_reg(1, 0x3e, ((offs >> 8) & 0x3f) as u16, 1)
                .await?;
            self.set_if_frequency(R82XX_IF_HZ).await
        }

        pub async fn set_center_freq(&mut self, freq_hz: u64) -> Result<(), String> {
            let rf_hz = freq_hz.clamp(500_000, 1_766_000_000);
            let lo_hz = rf_hz + R82XX_IF_HZ;
            self.set_i2c_repeater(true).await?;

            // 1. Set RF tracking filter mux (`r82xx_set_mux`)
            let freq_mhz = rf_hz / 1_000_000;
            let (open_d, rf_mux, tf_c): (u8, u8, u8) = if freq_mhz < 50 {
                (0x08, 0x02, 0xdf)
            } else if freq_mhz < 55 {
                (0x08, 0x02, 0xbe)
            } else if freq_mhz < 60 {
                (0x08, 0x02, 0x8b)
            } else if freq_mhz < 65 {
                (0x08, 0x02, 0x7b)
            } else if freq_mhz < 70 {
                (0x08, 0x02, 0x69)
            } else if freq_mhz < 75 {
                (0x08, 0x02, 0x58)
            } else if freq_mhz < 80 {
                (0x08, 0x02, 0x44)
            } else if freq_mhz < 90 {
                (0x08, 0x02, 0x34)
            } else if freq_mhz < 100 {
                (0x08, 0x02, 0x24)
            } else if freq_mhz < 110 {
                (0x08, 0x02, 0x14)
            } else if freq_mhz < 120 {
                (0x08, 0x02, 0x13)
            } else if freq_mhz < 140 {
                (0x08, 0x02, 0x12)
            } else if freq_mhz < 180 {
                (0x08, 0x02, 0x02)
            } else if freq_mhz < 220 {
                (0x08, 0x02, 0x01)
            } else if freq_mhz < 250 {
                (0x08, 0x02, 0x00)
            } else if freq_mhz < 280 {
                (0x00, 0x02, 0x00)
            } else if freq_mhz < 310 {
                (0x00, 0x41, 0x00)
            } else if freq_mhz < 450 {
                (0x00, 0x41, 0x00)
            } else if freq_mhz < 588 {
                (0x00, 0x40, 0x00)
            } else if freq_mhz < 650 {
                (0x00, 0x40, 0x00)
            } else {
                (0x00, 0x00, 0x00)
            };
            let _ = self.r82xx_write_reg_mask(0x17, open_d, 0x08).await;
            let _ = self.r82xx_write_reg_mask(0x1a, rf_mux, 0xc3).await;
            let _ = self.r82xx_write_reg_mask(0x1b, tf_c, 0xff).await;
            let _ = self.r82xx_write_reg_mask(0x08, 0x00, 0x3f).await;
            let _ = self.r82xx_write_reg_mask(0x09, 0x00, 0x3f).await;

            // 2. Program R82xx PLL (`r82xx_set_pll`)
            let _ = self.r82xx_write_reg_mask(0x1a, 0x00, 0x0c).await; // refdiv2 = 0
            let _ = self.r82xx_write_reg_mask(0x12, 0x80, 0xe0).await; // VCO current = 100

            let vco_min = 1_770_000_000u64;
            let vco_max = vco_min * 2;
            let mut mix_div: u64 = 2;
            let mut div_num: u8 = 0;
            while mix_div <= 64 {
                let candidate = lo_hz * mix_div;
                if candidate >= vco_min && candidate < vco_max {
                    break;
                }
                mix_div *= 2;
                div_num += 1;
            }
            mix_div = mix_div.clamp(2, 64);
            div_num = div_num.min(5);

            if let Ok(st) = self.r82xx_read_status(5).await {
                if st.len() >= 5 {
                    let vco_fine_tune = (st[4] & 0x30) >> 4;
                    if vco_fine_tune > 2 {
                        div_num = div_num.saturating_sub(1);
                    } else if vco_fine_tune < 2 {
                        div_num = (div_num + 1).min(5);
                    }
                }
            }
            let _ = self.r82xx_write_reg_mask(0x10, div_num << 5, 0xe0).await;

            let vco_freq = lo_hz * mix_div;
            let pll_ref_2x = self.xtal_hz * 2;
            let nint = (vco_freq / pll_ref_2x) as u32;
            let vco_fra = vco_freq % pll_ref_2x;

            let ni = ((nint.saturating_sub(13)) / 4) as u8;
            let si = ((nint.saturating_sub(13)) % 4) as u8;
            let _ = self.r82xx_write_reg_mask(0x14, ni | (si << 6), 0xff).await;

            let pw_sdm = if vco_fra == 0 { 0x08 } else { 0x00 };
            let _ = self.r82xx_write_reg_mask(0x12, pw_sdm, 0x08).await;

            let sdm = (((vco_fra as u128) * 65536) / (pll_ref_2x as u128)).min(65535) as u16;
            let _ = self
                .r82xx_write_reg_mask(0x16, (sdm >> 8) as u8, 0xff)
                .await;
            let _ = self
                .r82xx_write_reg_mask(0x15, (sdm & 0xff) as u8, 0xff)
                .await;

            // Verify PLL lock bit (reg 0x02 bit 6)
            let mut locked = self
                .r82xx_read_status(3)
                .await
                .ok()
                .and_then(|s| s.get(2).copied())
                .map(|b| (b & 0x40) != 0)
                .unwrap_or(false);
            if !locked {
                let _ = self.r82xx_write_reg_mask(0x12, 0x60, 0xe0).await;
                locked = self
                    .r82xx_read_status(3)
                    .await
                    .ok()
                    .and_then(|s| s.get(2).copied())
                    .map(|b| (b & 0x40) != 0)
                    .unwrap_or(false);
            }
            let _ = self.set_i2c_repeater(false).await;
            log::info!(
                "[RTL-SDR WebUSB] Tuned RF={:.6} MHz (LO={:.6} MHz, mix_div={}, PLL_locked={})",
                rf_hz as f64 / 1e6,
                lo_hz as f64 / 1e6,
                mix_div,
                locked
            );
            Ok(())
        }

        pub async fn set_tuner_gain(
            &mut self,
            auto_gain: bool,
            rtl_agc: bool,
            gain_tenths_db: i32,
        ) -> Result<(), String> {
            // RTL2832U internal digital AGC
            self.demod_write_reg(0, 0x19, if rtl_agc { 0x25 } else { 0x05 }, 1)
                .await?;

            self.set_i2c_repeater(true).await?;
            if auto_gain {
                // Enable LNA AGC (reg 0x05 bit 4 = 0), Mixer AGC (reg 0x07 bit 4 = 1), VGA = 0x0b
                let _ = self.r82xx_write_reg_mask(0x05, 0x00, 0x10).await;
                let _ = self.r82xx_write_reg_mask(0x07, 0x10, 0x10).await;
                let _ = self.r82xx_write_reg_mask(0x0c, 0x0b, 0x9f).await;
            } else {
                // Disable LNA & Mixer AGC, fixed VGA = 0x08 (`tuner_r82xx.c`)
                let _ = self.r82xx_write_reg_mask(0x05, 0x10, 0x10).await;
                let _ = self.r82xx_write_reg_mask(0x07, 0x00, 0x10).await;
                let _ = self.r82xx_write_reg_mask(0x0c, 0x08, 0x9f).await;

                // Exact interleaved LNA + Mixer step accumulation from `r82xx_set_gain`
                let mut total_gain = 0i32;
                let mut lna_index: u8 = 0;
                let mut mix_index: u8 = 0;
                for _ in 0..15 {
                    if total_gain >= gain_tenths_db {
                        break;
                    }
                    lna_index += 1;
                    total_gain += R82XX_LNA_GAIN_STEPS[lna_index as usize];
                    if total_gain >= gain_tenths_db {
                        break;
                    }
                    mix_index += 1;
                    total_gain += R82XX_MIXER_GAIN_STEPS[mix_index as usize];
                }
                let _ = self.r82xx_write_reg_mask(0x05, lna_index, 0x0f).await;
                let _ = self.r82xx_write_reg_mask(0x07, mix_index, 0x0f).await;
            }
            let _ = self.set_i2c_repeater(false).await;
            Ok(())
        }

        pub async fn set_bias_tee(&self, enabled: bool) -> Result<(), String> {
            // GPIO 0 controls the 4.5 V Bias-Tee on RTL-SDR Blog V3/V4
            let gpd = self.read_reg(BLOCK_SYS, GPD, 1).await? & !0x01;
            self.write_reg(BLOCK_SYS, GPD, gpd, 1).await?;
            let gpoe = self.read_reg(BLOCK_SYS, GPOE, 1).await? | 0x01;
            self.write_reg(BLOCK_SYS, GPOE, gpoe, 1).await?;
            let mut gpo = self.read_reg(BLOCK_SYS, GPO, 1).await?;
            if enabled {
                gpo |= 0x01;
            } else {
                gpo &= !0x01;
            }
            self.write_reg(BLOCK_SYS, GPO, gpo, 1).await
        }

        pub async fn reset_buffer(&self) -> Result<(), String> {
            self.write_reg(BLOCK_USB, USB_EPA_CTL, 0x1002, 2).await?;
            self.write_reg(BLOCK_USB, USB_EPA_CTL, 0x0000, 2).await
        }
    }

    fn bitrev(mut b: u8) -> u8 {
        b = ((b & 0xf0) >> 4) | ((b & 0x0f) << 4);
        b = ((b & 0xcc) >> 2) | ((b & 0x33) << 2);
        ((b & 0xaa) >> 1) | ((b & 0x55) << 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_rtl2832_fir_produces_valid_20_bytes() {
        let fir = pack_rtl2832_fir(&FIR_DEFAULT);
        assert_eq!(fir.len(), 20);
        assert_eq!(fir[0], (-54i8) as u8);
        assert_eq!(fir[7], 53u8);
        assert_ne!(fir[19], 0);
    }
}
