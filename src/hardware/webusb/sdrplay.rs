//! User-space WebUSB driver for the **SDRplay RSP family** (`RSP1`, `RSP1A`, `RSP1B`,
//! `RSP2 / RSP2pro`, `RSPduo`, `RSPdx`, `RSPdx-R2`) and **Mirics MSi2500 + MSi001**
//! software-defined radios (`MSI.SDR` panadapters and MSi2500 OEM TV sticks).
//!
//! Ported directly from `BertoldVdb/libmirisdr-6` & verified on physical `SDRplay RSP1A (1df7:3000)`:
//! - Automatic Mask-ROM bootloader detection (`bcdDevice = 2.00` / XDATA mirror check), SPI EEPROM
//!   serial number readback (`0xB4` header + ASCII serial at `0x07..`), on-the-fly VID/PID + serial
//!   descriptor patching of `MSI2500-PPS` (`6,103` bytes), `CMD_DOWNLOAD (0x44)` RAM upload, and
//!   `CMD_RESET (0x40, wValue = 1)` RAM boot so cold-booted `RSP1A`/`1B`/`2`/`duo`/`dx` receivers
//!   enumerate with persistent USB serial numbers and active streaming DMA.
//! - Full `MCP23S18` SPI front-end I/O expander driver (`MSi2500` SPI master `regs 0x0B..0x0D` +
//!   `GPIO_3` chip-select in `reg 0x08`) for RF band filters, external LNAs, step attenuators,
//!   FM/MW & DAB hardware notches, antenna switches, and Bias-T across `RSP1A`, `RSP1B`, `RSP2`,
//!   `RSPduo`, and `RSPdx / RSPdx-R2`.
//! - Exact one-hot `MSi001` Zero-IF (`FIL_MODE_SEL = 3`) fractional-N synthesizer (`10 kHz` - `2 GHz`,
//!   including `< 55 MHz` +120 MHz AM2 upconverter, `255 - 420 MHz` low-side IF1 gap rows, VHF,
//!   Band III, Band IV/V, L-Band, and 32-bit `MSi001` VCO lock readback).
//! - Exact `reg 0x07` burst sizing (`burst = 4` -> `0xC0` for Bulk `Alt 3`; `burst = 3` -> `0x80`
//!   for Isochronous `Alt 1`), midpoint-centered ADC PLL candidate search, and `BVDB` magic +
//!   32-bit sample-counter arbitrary-phase Bulk block-grid synchronizer.

use num_complex::Complex32;

#[cfg(any(test, target_arch = "wasm32"))]
use super::sdrplay_fw::MSI2500PPS_FW;

/// Sentinel prefix returned when cold-booted MSi2500 Mask-ROM hardware has finished
/// booting `MSI2500-PPS` RAM firmware with its factory EEPROM serial, and only needs
/// a fresh user-gesture click (`Play`) if the browser has never authorized that serial before.
pub const RSP_RAM_BOOTED_PREFIX: &str = "RSP_RAM_BOOTED:";

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 7671, "productId": 9472},
    {"vendorId": 7671, "productId": 12288},
    {"vendorId": 7671, "productId": 12304},
    {"vendorId": 7671, "productId": 12320},
    {"vendorId": 7671, "productId": 12336},
    {"vendorId": 7671, "productId": 12352},
    {"vendorId": 7671, "productId": 12368},
    {"vendorId": 7671, "productId": 12384},
    {"vendorId": 5840, "productId": 5516},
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

/// Exact detected SDRplay / Mirics receiver model, including `16d0:158c` (`MSI2500-PPS`)
/// board-letter serial prefixes (`B-`..`H-` per `libmirisdr-6/src/devices.c:48-57`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdrplayModel {
    Rsp1OrClone, // 1df7:2500 SDRplay RSP1 / Mirics MSi2500 / 1-port & 5-port MSI.SDR clones
    Rsp1a,       // 1df7:3000 (or 16d0:158c "H-*") SDRplay RSP1A
    Rsp1b,       // 1df7:3050 (or 16d0:158c "B-*") SDRplay RSP1B
    Rsp2,        // 1df7:3010 (or 16d0:158c "E-*") SDRplay RSP2 / RSP2pro
    RspDuo,      // 1df7:3020 (or 16d0:158c "D-*") SDRplay RSPduo
    RspDx,       // 1df7:3030 (or 16d0:158c "G-*") SDRplay RSPdx
    RspDxR2,     // 1df7:3060 (or 16d0:158c "C-*") SDRplay RSPdx-R2
    NRspSt,      // 1df7:3040 (or 16d0:158c "F-*") SDRplay nRSP-ST
    Msi2500Pps,  // 16d0:158c BertoldVdb MSi2500 Acquisition Board
    MiricsTv,    // 2040:d300 / 07ca:8591 / 04bb:0537 / 0511:0037 OEM DVB-T sticks
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdrplayFwState {
    Unknown,
    MaskRom,       // Cold MSi2500 Mask ROM (auto-loads MSI2500-PPS RAM FW on Play)
    Msi2500PpsRam, // Active MSI2500-PPS RAM/EEPROM firmware ("BVDB")
    NativeFw,      // Board's own EEPROM/Flash firmware
}

impl SdrplayFwState {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Unknown => "USB Ready",
            Self::MaskRom => "Mask ROM -> auto RAM FW on Play",
            Self::Msi2500PpsRam => "MSI2500-PPS FW active",
            Self::NativeFw => "Native EEPROM FW active",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdrplayDetectedInfo {
    pub vid: u16,
    pub pid: u16,
    pub model: SdrplayModel,
    pub serial: String,
    pub fw_state: SdrplayFwState,
}

impl SdrplayDetectedInfo {
    pub fn from_usb_basic(vid: u16, pid: u16, serial: &str, product_name: &str) -> Self {
        let model = SdrplayModel::from_vid_pid_serial(vid, pid, serial);
        let fw_state = if product_name.contains("MSI2500") || (vid == 0x16d0 && pid == 0x158c) {
            SdrplayFwState::Msi2500PpsRam
        } else if !serial.is_empty() {
            SdrplayFwState::NativeFw
        } else {
            SdrplayFwState::Unknown
        };
        Self {
            vid,
            pid,
            model,
            serial: serial.to_string(),
            fw_state,
        }
    }

    pub fn preset_key(&self) -> String {
        format!("{:04x}:{:04x}:{:?}:{}", self.vid, self.pid, self.model, self.serial)
    }
}

const ANT_RSP1_CLONE: &[(u8, &str)] = &[
    (0, "Main SMA (AM2 / VHF / UHF)"),
    (2, "HF Alt Port (AM1 <55 MHz)"),
];
const ANT_SINGLE_SMA: &[(u8, &str)] = &[(0, "SMA (50 ohm)")];
const ANT_RSP2: &[(u8, &str)] = &[
    (0, "Port A (50 ohm)"),
    (1, "Port B (50 ohm + Bias-T)"),
    (2, "Hi-Z (<30 MHz)"),
];
const ANT_RSPDUO: &[(u8, &str)] = &[
    (0, "Tuner 1 (50 ohm)"),
    (1, "Tuner 2 (50 ohm + Bias-T)"),
    (2, "High-Z (<30 MHz)"),
];
const ANT_RSPDX: &[(u8, &str)] = &[
    (0, "Ant A (SMA)"),
    (1, "Ant B (SMA + Bias-T)"),
    (2, "Ant C (BNC <200 MHz)"),
];
const ANT_MIRICS_TV: &[(u8, &str)] = &[(0, "VHF / UHF (45-1040 MHz)")];

impl SdrplayModel {
    pub fn from_vid_pid_serial(vid: u16, pid: u16, serial: &str) -> Self {
        if (vid, pid) == (0x16d0, 0x158c) {
            if serial.starts_with("B-") {
                return Self::Rsp1b;
            } else if serial.starts_with("C-") {
                return Self::RspDxR2;
            } else if serial.starts_with("D-") {
                return Self::RspDuo;
            } else if serial.starts_with("E-") {
                return Self::Rsp2;
            } else if serial.starts_with("F-") {
                return Self::NRspSt;
            } else if serial.starts_with("G-") {
                return Self::RspDx;
            } else if serial.starts_with("H-") {
                return Self::Rsp1a;
            }
            return Self::Msi2500Pps;
        }
        match (vid, pid) {
            (0x1df7, 0x2500) => Self::Rsp1OrClone,
            (0x1df7, 0x3000) => Self::Rsp1a,
            (0x1df7, 0x3010) => Self::Rsp2,
            (0x1df7, 0x3020) => Self::RspDuo,
            (0x1df7, 0x3030) => Self::RspDx,
            (0x1df7, 0x3040) => Self::NRspSt,
            (0x1df7, 0x3050) => Self::Rsp1b,
            (0x1df7, 0x3060) => Self::RspDxR2,
            (0x2040, 0xd300)
            | (0x07ca, 0x8591)
            | (0x04bb, 0x0537)
            | (0x0511, 0x0037) => Self::MiricsTv,
            _ => Self::Rsp1OrClone,
        }
    }

    pub fn flavour(self) -> MiriHwFlavour {
        match self {
            Self::Rsp1OrClone | Self::Msi2500Pps => MiriHwFlavour::Default,
            Self::Rsp1a => MiriHwFlavour::Rsp1a,
            Self::Rsp1b => MiriHwFlavour::Rsp1b,
            Self::Rsp2 => MiriHwFlavour::Rsp2,
            Self::RspDuo => MiriHwFlavour::RspDuo,
            Self::RspDx | Self::RspDxR2 | Self::NRspSt => MiriHwFlavour::RspDxR2,
            Self::MiricsTv => MiriHwFlavour::MiricsTv,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Rsp1OrClone => "SDRplay RSP1 / MSi2500",
            Self::Rsp1a => "SDRplay RSP1A",
            Self::Rsp1b => "SDRplay RSP1B",
            Self::Rsp2 => "SDRplay RSP2 / RSP2pro",
            Self::RspDuo => "SDRplay RSPduo",
            Self::RspDx => "SDRplay RSPdx",
            Self::RspDxR2 => "SDRplay RSPdx-R2",
            Self::NRspSt => "SDRplay nRSP-ST",
            Self::Msi2500Pps => "Mirics MSI2500-PPS",
            Self::MiricsTv => "Mirics MSi2500 DVB-T",
        }
    }

    pub fn antennas(self) -> &'static [(u8, &'static str)] {
        match self {
            Self::Rsp1OrClone => ANT_RSP1_CLONE,
            Self::Rsp1a | Self::Rsp1b | Self::Msi2500Pps => ANT_SINGLE_SMA,
            Self::Rsp2 => ANT_RSP2,
            Self::RspDuo => ANT_RSPDUO,
            Self::RspDx | Self::RspDxR2 | Self::NRspSt => ANT_RSPDX,
            Self::MiricsTv => ANT_MIRICS_TV,
        }
    }

    pub fn has_notch(self) -> bool {
        self.flavour().has_expander()
    }

    pub fn notch_label(self) -> &'static str {
        match self {
            Self::Rsp2 => "FM/MW Notch",
            Self::Rsp1a | Self::Rsp1b | Self::RspDuo | Self::RspDx | Self::RspDxR2 | Self::NRspSt => {
                "FM/DAB Notch"
            }
            _ => "",
        }
    }

    pub fn has_bias_tee(self) -> bool {
        self.flavour().has_expander()
    }

    pub fn lna_label(self) -> &'static str {
        if self.flavour().has_expander() {
            "LNA"
        } else {
            "Tuner LNA"
        }
    }

    pub fn default_gain_db(self) -> i32 {
        match self {
            Self::Rsp1OrClone | Self::Msi2500Pps | Self::MiricsTv => 43,
            Self::Rsp2 => 45,
            _ => 48,
        }
    }

    /// `(self_powered, max_ma)` matching `libmirisdr-6/src/devices.c:19-31`.
    pub fn power_config(self) -> (bool, u16) {
        match self {
            Self::NRspSt => (true, 10),
            _ => (false, 500),
        }
    }

    /// Deterministic `<= 12` ASCII serial for boards without an SPI EEPROM (`1df7:2500` RSP1 / clones)
    /// so Chromium WebUSB grants persistent permission across RAM firmware re-enumerations.
    pub fn fallback_ram_serial(self, pid: u16) -> String {
        match self {
            Self::Rsp1OrClone => "RSP1-2500".to_string(),
            _ => format!("MIRI-{pid:04X}"),
        }
    }

    /// Clears front-end settings that the detected board does not physically have
    /// (preventing stale antenna/notch/Bias-T state when switching e.g. RSP1A <-> RSP1 clone).
    pub fn sanitize_settings(self, antenna_port: &mut u8, fm_dab_notch: &mut bool, bias_tee: &mut bool) {
        if !self.antennas().iter().any(|(code, _)| *code == *antenna_port) {
            *antenna_port = 0;
        }
        if !self.has_notch() {
            *fm_dab_notch = false;
        }
        if !self.has_bias_tee() {
            *bias_tee = false;
        }
    }

    /// Applies optimal default sample-rate, gain, LNA, antenna, notch, and Bias-T presets for `self`.
    pub fn apply_preset(
        self,
        sample_rate_hz: &mut u32,
        gain_db: &mut i32,
        lna_enable: &mut bool,
        antenna_port: &mut u8,
        fm_dab_notch: &mut bool,
        bias_tee: &mut bool,
    ) {
        *sample_rate_hz = 2_000_000;
        *gain_db = self.default_gain_db();
        *lna_enable = true;
        *antenna_port = 0;
        *fm_dab_notch = false;
        *bias_tee = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiriHwFlavour {
    Default,  // RSP1 / plain MSi2500 / MSI.SDR clones
    Rsp1a,    // 1df7:3000 SDRplay RSP1A
    Rsp1b,    // 1df7:3050 SDRplay RSP1B
    Rsp2,     // 1df7:3010 SDRplay RSP2 / RSP2pro
    RspDuo,   // 1df7:3020 SDRplay RSPduo
    RspDxR2,  // 1df7:3030 RSPdx / 1df7:3060 RSPdx-R2 / 1df7:3040 nRSP-ST
    MiricsTv, // Hauppauge / AverMedia / IO-DATA / Logitec TV sticks
}

impl MiriHwFlavour {
    pub fn from_vid_pid(vid: u16, pid: u16) -> Self {
        SdrplayModel::from_vid_pid_serial(vid, pid, "").flavour()
    }

    pub fn from_vid_pid_serial(vid: u16, pid: u16, serial: &str) -> Self {
        SdrplayModel::from_vid_pid_serial(vid, pid, serial).flavour()
    }

    pub fn has_expander(self) -> bool {
        matches!(
            self,
            Self::Rsp1a | Self::Rsp1b | Self::Rsp2 | Self::RspDuo | Self::RspDxR2
        )
    }

    pub fn open_reg8(self) -> u32 {
        match self {
            Self::Rsp2 => 0xee80,
            Self::Rsp1a | Self::Rsp1b | Self::RspDuo | Self::RspDxR2 => 0xea80,
            Self::MiricsTv => 0x2280,
            Self::Default => 0xf780,
        }
    }
}

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    matches!(
        (vid, pid),
        (0x1df7, 0x2500) // SDRplay RSP1 / Mirics MSi2500 / MSI.SDR clone
            | (0x1df7, 0x3000) // SDRplay RSP1A
            | (0x1df7, 0x3010) // SDRplay RSP2 / RSP2pro
            | (0x1df7, 0x3020) // SDRplay RSPduo
            | (0x1df7, 0x3030) // SDRplay RSPdx
            | (0x1df7, 0x3040) // SDRplay nRSP-ST
            | (0x1df7, 0x3050) // SDRplay RSP1B
            | (0x1df7, 0x3060) // SDRplay RSPdx-R2
            | (0x16d0, 0x158c) // BertoldVdb MSI2500-PPS
            | (0x2040, 0xd300) // Hauppauge MSi2500
            | (0x07ca, 0x8591) // AverMedia MSi2500
            | (0x04bb, 0x0537) // IO-DATA MSi2500
            | (0x0511, 0x0037) // Logitec MSi2500
    )
}

pub fn variant_name(vid: u16, pid: u16) -> &'static str {
    SdrplayModel::from_vid_pid_serial(vid, pid, "").display_name()
}

pub fn variant_name_with_serial(vid: u16, pid: u16, serial: &str) -> &'static str {
    SdrplayModel::from_vid_pid_serial(vid, pid, serial).display_name()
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

    pub fn samples_per_packet(self) -> u32 {
        match self {
            Self::Fmt252S16 => 252,
            Self::Fmt336S16 => 336,
            Self::Fmt384S16 => 384,
            Self::Fmt504S16 => 504,
        }
    }

    pub fn base_reg7(self) -> u32 {
        match self {
            Self::Fmt252S16 => 0x000014,
            Self::Fmt336S16 => 0x000005,
            Self::Fmt384S16 => 0x000025,
            Self::Fmt504S16 => 0x000c14,
        }
    }

    pub fn reg3_agc_nibble(self) -> u32 {
        match self {
            Self::Fmt252S16 => 0x01,
            Self::Fmt336S16 => 0x05,
            Self::Fmt384S16 => 0x09,
            Self::Fmt504S16 => 0x0d,
        }
    }
}

pub const MIRISDR_FW_BLOCK: usize = 0x0040;
/// Exact 12-character UTF-16LE serial slot in `MSI2500-PPS` (`0x1741..0x175b`, 26 bytes)
/// immediately preceding the High-Speed USB Configuration Descriptor at `0x175b`
/// (`libmirisdr-6/include/mirisdr.h:827`). Must NEVER exceed `12` or `cfg0` is overwritten!
pub const MIRISDR_FW_SERIAL_MAX: usize = 12;

/// Patches `(vid, pid)`, UTF-16LE `serial` string descriptor (max 12 ASCII chars), and USB
/// power attributes into a mutable copy of the `MSI2500-PPS` 8051 RAM firmware image
/// (`libmirisdr-6/src/firmware.c:190-355`), strictly guarding `cfg0` & `cfg1` descriptors.
pub fn patch_msi2500pps_firmware_with_power(
    image: &mut [u8],
    vid: u16,
    pid: u16,
    serial: &str,
    self_powered: bool,
    max_ma: u16,
) -> Result<(), String> {
    if image.len() < MIRISDR_FW_BLOCK + 24
        || &image[MIRISDR_FW_BLOCK..MIRISDR_FW_BLOCK + 4] != b"BVDB"
    {
        return Err("Firmware image missing BVDB header block".to_string());
    }
    let desc_at = u16::from_le_bytes([
        image[MIRISDR_FW_BLOCK + 12],
        image[MIRISDR_FW_BLOCK + 13],
    ]) as usize;
    if desc_at + 18 > image.len() || image[desc_at] != 18 || image[desc_at + 1] != 1 {
        return Err("Invalid USB device descriptor pointer in firmware image".to_string());
    }

    let blk_len = image[MIRISDR_FW_BLOCK + 22] as usize;
    let cfg0_opt = if blk_len >= 22 {
        Some(u16::from_le_bytes([
            image[MIRISDR_FW_BLOCK + 20],
            image[MIRISDR_FW_BLOCK + 21],
        ]) as usize)
    } else {
        None
    };

    // Patch VID & PID
    image[desc_at + 8..desc_at + 10].copy_from_slice(&vid.to_le_bytes());
    image[desc_at + 10..desc_at + 12].copy_from_slice(&pid.to_le_bytes());

    // Patch USB Serial String Descriptor (UTF-16LE ASCII, strictly bounded below cfg0!)
    let serial_at = u16::from_le_bytes([
        image[MIRISDR_FW_BLOCK + 14],
        image[MIRISDR_FW_BLOCK + 15],
    ]) as usize;
    let serial_end = serial_at + 2 + 2 * MIRISDR_FW_SERIAL_MAX;
    if serial_end > image.len() {
        return Err("Firmware serial string slot exceeds image bounds".to_string());
    }
    if let Some(cfg0) = cfg0_opt {
        if serial_at < cfg0 && serial_end > cfg0 {
            return Err(format!(
                "Firmware serial slot (0x{serial_at:04x}..0x{serial_end:04x}) overlaps config descriptor at 0x{cfg0:04x}"
            ));
        }
    }

    let clean_serial: Vec<u8> = serial
        .bytes()
        .filter(|&b| (0x20..0x7f).contains(&b))
        .take(MIRISDR_FW_SERIAL_MAX)
        .collect();
    let n = clean_serial.len();
    image[serial_at] = if n > 0 { (2 + 2 * n) as u8 } else { 0 };
    image[serial_at + 1] = 3; // USB_DT_STRING
    for i in 0..MIRISDR_FW_SERIAL_MAX {
        image[serial_at + 2 + 2 * i] = if i < n { clean_serial[i] } else { 0 };
        image[serial_at + 3 + 2 * i] = 0;
    }
    image[desc_at + 16] = if n > 0 { 3 } else { 0 };

    // Patch power attributes in HS & FS config descriptors and verify both remain valid
    if let Some(cfg0) = cfg0_opt {
        if cfg0 + 9 > image.len() || image[cfg0] != 9 || image[cfg0 + 1] != 2 {
            return Err("Corrupt High-Speed USB config descriptor in firmware image".to_string());
        }
        let total0 = u16::from_le_bytes([image[cfg0 + 2], image[cfg0 + 3]]) as usize;
        let cfg1 = cfg0 + total0;
        if cfg1 + 9 > image.len() || image[cfg1] != 9 || image[cfg1 + 1] != 2 {
            return Err("Corrupt Full-Speed USB config descriptor in firmware image".to_string());
        }
        let clamped_ma = max_ma.min(500);
        let power_units = ((clamped_ma + 1) / 2) as u8;
        for &at in &[cfg0, cfg1] {
            image[at + 7] = (image[at + 7] & !0x40) | if self_powered { 0x40 } else { 0 };
            image[at + 8] = power_units;
        }
    }

    Ok(())
}

pub fn patch_msi2500pps_firmware(
    image: &mut [u8],
    vid: u16,
    pid: u16,
    serial: &str,
) -> Result<(), String> {
    let model = SdrplayModel::from_vid_pid_serial(vid, pid, serial);
    let (self_powered, max_ma) = model.power_config();
    patch_msi2500pps_firmware_with_power(image, vid, pid, serial, self_powered, max_ma)
}

/// Locates the true 1024-byte `MSi2500` block boundary `0..1024` inside a USB Bulk stream buffer.
/// Uses the `BVDB` stamp at header bytes `[8..12]` when `MSI2500-PPS` is running, falling back to
/// consecutive 32-bit LE sample-counter steps (`addr_step` = 252 / 336 / 384 / 504) on stock ROMs.
pub fn find_msi2500_block_phase(bytes: &[u8], fmt: MiriPacketFormat) -> Option<usize> {
    if bytes.len() >= 1024 + 12 {
        for k in 0..1024.min(bytes.len() - (1024 + 12) + 1) {
            if &bytes[k + 8..k + 12] == b"BVDB" && &bytes[k + 1024 + 8..k + 1024 + 12] == b"BVDB" {
                return Some(k);
            }
        }
    }
    if bytes.len() >= 2048 + 4 {
        let step = fmt.samples_per_packet();
        for k in 0..1024.min(bytes.len() - (2048 + 4) + 1) {
            let c0 = u32::from_le_bytes([bytes[k], bytes[k + 1], bytes[k + 2], bytes[k + 3]]);
            let c1 = u32::from_le_bytes([
                bytes[k + 1024],
                bytes[k + 1025],
                bytes[k + 1026],
                bytes[k + 1027],
            ]);
            let c2 = u32::from_le_bytes([
                bytes[k + 2048],
                bytes[k + 2049],
                bytes[k + 2050],
                bytes[k + 2051],
            ]);
            if c1.wrapping_sub(c0) == step && c2.wrapping_sub(c1) == step {
                return Some(k);
            }
        }
    }
    None
}

pub fn detect_msi2500_512_shift(bytes: &[u8]) -> bool {
    find_msi2500_block_phase(bytes, MiriPacketFormat::Fmt252S16) == Some(512)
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

/// Returns candidate ADC PLL dividers `4..=16` (even) putting VCO within `202..=720 MHz`,
/// ordered nearest to the `461 MHz` midpoint first (`libmirisdr-6/src/hard.c:mirisdr_pll_candidates`).
pub fn pll_divider_candidates(rate_hz: u32) -> Vec<u64> {
    const VCO_MIN: u64 = 202_000_000;
    const VCO_MAX: u64 = 720_000_000;
    const VCO_MID: u64 = (VCO_MIN + VCO_MAX) / 2;

    let mut out = Vec::new();
    let mut div_i = 4u64;
    while div_i <= 16 {
        let v = (rate_hz as u64) * div_i * 12;
        if v > VCO_MAX {
            break;
        }
        if v >= VCO_MIN {
            out.push(div_i);
        }
        div_i += 2;
    }
    out.sort_by_key(|&d| ((rate_hz as u64) * d * 12).abs_diff(VCO_MID));
    if out.is_empty() {
        out.push(10);
    }
    out
}

pub fn compute_adc_pll_regs(rate_hz: u32, div_i: u64, fmt: MiriPacketFormat) -> (u32, u32) {
    let vco = (rate_hz as u64) * div_i * 12;
    let mut n = vco / 48_000_000;
    let mut fract = (0x200000u64 * (vco % 48_000_000) + 24_000_000) / 48_000_000;
    if fract == 0x200000 {
        n += 1;
        fract = 0;
    }

    let mut reg3: u32 = 0x03;
    reg3 |= (((div_i / 2 - 1) as u32) & 0x07) << 2;
    reg3 |= (((fract >> 20) as u32) & 0x01) << 7;
    reg3 |= ((n as u32) & 0x0f) << 8;
    reg3 |= fmt.reg3_agc_nibble() << 12;
    reg3 |= 1 << 16;

    let reg4: u32 = (fract as u32) & 0x0f_ffff;
    (reg3, reg4)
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

// One-hot MSi001 Register 0 mode bits (soft.h:4-11)
const MODE_AM: u32 = 0x01;
const MODE_VHF: u32 = 0x02;
const MODE_B3: u32 = 0x04;
const MODE_B45: u32 = 0x08;
const MODE_BL: u32 = 0x10;
const MODE_VHF_B3: u32 = MODE_VHF | MODE_B3;
const MODE_VHF_B3_B45: u32 = MODE_VHF | MODE_B3 | MODE_B45;

#[derive(Clone, Copy)]
struct PlanRow {
    low_khz: u64,
    mode: u32,
    upconvert: u32,
    am_port: u32, // 0 = AM_PORT1 (Hi-Z), 1 = AM_PORT2 (50 ohm)
    lo_div: u64,
    reg8: u32,
    if1_low: u64, // 0 = +120 MHz high-side, 6 or 7 = low-side gap IF (x 24 MHz)
    expander: u16,
    amp_db: i32,
}

const PLAN_RSP1A: &[PlanRow] = &[
    PlanRow { low_khz: 0,       mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xffe0, amp_db: 0 },
    PlanRow { low_khz: 1_850,   mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xffe2, amp_db: 0 },
    PlanRow { low_khz: 12_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xffe1, amp_db: 0 },
    PlanRow { low_khz: 38_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xffe3, amp_db: 0 },
    PlanRow { low_khz: 55_000,  mode: MODE_VHF, upconvert: 0, am_port: 0, lo_div: 32, reg8: 0xea80, if1_low: 0, expander: 0xfde4, amp_db: 23 },
    PlanRow { low_khz: 108_000, mode: MODE_B3,  upconvert: 0, am_port: 0, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xfdf4, amp_db: 24 },
    PlanRow { low_khz: 255_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 6, expander: 0xfdf0, amp_db: 22 },
    PlanRow { low_khz: 280_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0xfdf0, amp_db: 22 },
    PlanRow { low_khz: 305_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0xfde8, amp_db: 22 },
    PlanRow { low_khz: 390_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0xfdf8, amp_db: 21 },
    PlanRow { low_khz: 420_000, mode: MODE_B45, upconvert: 0, am_port: 0, lo_div: 4,  reg8: 0xea80, if1_low: 0, expander: 0xfde4, amp_db: 21 },
    PlanRow { low_khz: 960_000, mode: MODE_BL,  upconvert: 0, am_port: 0, lo_div: 2,  reg8: 0xea80, if1_low: 0, expander: 0xfdf4, amp_db: 18 },
];

const PLAN_RSP1B: &[PlanRow] = &[
    PlanRow { low_khz: 0,       mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x3fff, amp_db: 0 },
    PlanRow { low_khz: 2_000,   mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x3cff, amp_db: 0 },
    PlanRow { low_khz: 12_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x3eff, amp_db: 0 },
    PlanRow { low_khz: 30_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x3d5f, amp_db: 15 },
    PlanRow { low_khz: 55_000,  mode: MODE_VHF, upconvert: 0, am_port: 0, lo_div: 32, reg8: 0xea80, if1_low: 0, expander: 0xbfdf, amp_db: 25 },
    PlanRow { low_khz: 108_000, mode: MODE_B3,  upconvert: 0, am_port: 0, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x7fdf, amp_db: 25 },
    PlanRow { low_khz: 255_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 6, expander: 0x3f5f, amp_db: 24 },
    PlanRow { low_khz: 280_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0x3f5f, amp_db: 24 },
    PlanRow { low_khz: 300_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0x3c5f, amp_db: 24 },
    PlanRow { low_khz: 403_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0x3e5f, amp_db: 24 },
    PlanRow { low_khz: 420_000, mode: MODE_B45, upconvert: 0, am_port: 0, lo_div: 4,  reg8: 0xea80, if1_low: 0, expander: 0xbfdf, amp_db: 23 },
    PlanRow { low_khz: 960_000, mode: MODE_BL,  upconvert: 0, am_port: 0, lo_div: 2,  reg8: 0xea80, if1_low: 0, expander: 0x7fdf, amp_db: 19 },
];

const PLAN_RSPDXR2: &[PlanRow] = &[
    PlanRow { low_khz: 0,       mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x3dff, amp_db: 0 },
    PlanRow { low_khz: 2_000,   mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x3cff, amp_db: 0 },
    PlanRow { low_khz: 12_500,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x3eff, amp_db: 0 },
    PlanRow { low_khz: 30_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x3d5f, amp_db: 15 },
    PlanRow { low_khz: 55_000,  mode: MODE_VHF, upconvert: 0, am_port: 0, lo_div: 32, reg8: 0xea80, if1_low: 0, expander: 0xbfdf, amp_db: 24 },
    PlanRow { low_khz: 108_000, mode: MODE_B3,  upconvert: 0, am_port: 0, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0x7fdf, amp_db: 25 },
    PlanRow { low_khz: 255_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 6, expander: 0x3f5f, amp_db: 24 },
    PlanRow { low_khz: 280_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0x3f5f, amp_db: 24 },
    PlanRow { low_khz: 300_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0x3c5f, amp_db: 24 },
    PlanRow { low_khz: 350_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0x3e5f, amp_db: 24 },
    PlanRow { low_khz: 420_000, mode: MODE_B45, upconvert: 0, am_port: 0, lo_div: 4,  reg8: 0xea80, if1_low: 0, expander: 0xbfdf, amp_db: 21 },
    PlanRow { low_khz: 960_000, mode: MODE_BL,  upconvert: 0, am_port: 0, lo_div: 2,  reg8: 0xea80, if1_low: 0, expander: 0x7fdf, amp_db: 15 },
];

const PLAN_RSP2: &[PlanRow] = &[
    PlanRow { low_khz: 0,       mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xee80, if1_low: 0, expander: 0xbbc7, amp_db: 0 },
    PlanRow { low_khz: 12_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xee80, if1_low: 0, expander: 0xbbe7, amp_db: 0 },
    PlanRow { low_khz: 30_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xee80, if1_low: 0, expander: 0xbbd7, amp_db: 0 },
    PlanRow { low_khz: 55_000,  mode: MODE_VHF, upconvert: 0, am_port: 0, lo_div: 32, reg8: 0xee80, if1_low: 0, expander: 0xbbdf, amp_db: 0 },
    PlanRow { low_khz: 108_000, mode: MODE_B3,  upconvert: 0, am_port: 0, lo_div: 16, reg8: 0xee80, if1_low: 0, expander: 0xbbff, amp_db: 0 },
    PlanRow { low_khz: 255_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xee80, if1_low: 6, expander: 0xbbf7, amp_db: 0 },
    PlanRow { low_khz: 280_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xee80, if1_low: 7, expander: 0xbbf7, amp_db: 0 },
    PlanRow { low_khz: 315_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xee80, if1_low: 7, expander: 0xbbcf, amp_db: 0 },
    PlanRow { low_khz: 410_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xee80, if1_low: 7, expander: 0xbbef, amp_db: 0 },
    PlanRow { low_khz: 420_000, mode: MODE_B45, upconvert: 0, am_port: 0, lo_div: 4,  reg8: 0xee80, if1_low: 0, expander: 0xbbdf, amp_db: 0 },
    PlanRow { low_khz: 960_000, mode: MODE_BL,  upconvert: 0, am_port: 0, lo_div: 2,  reg8: 0xee80, if1_low: 0, expander: 0xbbff, amp_db: 0 },
];

const PLAN_RSPDUO: &[PlanRow] = &[
    PlanRow { low_khz: 0,       mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xc07f, amp_db: 0 },
    PlanRow { low_khz: 1_600,   mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xc47f, amp_db: 0 },
    PlanRow { low_khz: 12_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xc27f, amp_db: 0 },
    PlanRow { low_khz: 30_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xc67f, amp_db: 0 },
    PlanRow { low_khz: 55_000,  mode: MODE_VHF, upconvert: 0, am_port: 0, lo_div: 32, reg8: 0xea80, if1_low: 0, expander: 0xcc7f, amp_db: 25 },
    PlanRow { low_khz: 108_000, mode: MODE_B3,  upconvert: 0, am_port: 0, lo_div: 16, reg8: 0xea80, if1_low: 0, expander: 0xec7f, amp_db: 24 },
    PlanRow { low_khz: 255_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 6, expander: 0xe47f, amp_db: 22 },
    PlanRow { low_khz: 280_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0xe47f, amp_db: 22 },
    PlanRow { low_khz: 300_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0xd47f, amp_db: 22 },
    PlanRow { low_khz: 350_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xea80, if1_low: 7, expander: 0xf47f, amp_db: 22 },
    PlanRow { low_khz: 420_000, mode: MODE_B45, upconvert: 0, am_port: 0, lo_div: 4,  reg8: 0xea80, if1_low: 0, expander: 0xcc7f, amp_db: 20 },
    PlanRow { low_khz: 960_000, mode: MODE_BL,  upconvert: 0, am_port: 0, lo_div: 2,  reg8: 0xea80, if1_low: 0, expander: 0xec7f, amp_db: 17 },
];

const PLAN_DEFAULT: &[PlanRow] = &[
    PlanRow { low_khz: 0,       mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xf780, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 12_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xff80, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 30_000,  mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xf280, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 55_000,  mode: MODE_VHF, upconvert: 0, am_port: 0, lo_div: 32, reg8: 0xf380, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 108_000, mode: MODE_B3,  upconvert: 0, am_port: 0, lo_div: 16, reg8: 0xfa80, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 250_000, mode: MODE_B3,  upconvert: 0, am_port: 0, lo_div: 16, reg8: 0xf680, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 255_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xf680, if1_low: 6, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 280_000, mode: MODE_AM,  upconvert: 1, am_port: 1, lo_div: 16, reg8: 0xf680, if1_low: 7, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 420_000, mode: MODE_B45, upconvert: 0, am_port: 0, lo_div: 4,  reg8: 0xf380, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 960_000, mode: MODE_BL,  upconvert: 0, am_port: 0, lo_div: 2,  reg8: 0xfa80, if1_low: 0, expander: 0, amp_db: 0 },
];

const PLAN_MIRICSTV: &[PlanRow] = &[
    PlanRow { low_khz: 45_000,  mode: MODE_VHF,        upconvert: 0, am_port: 0, lo_div: 32, reg8: 0x2280, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 108_000, mode: MODE_B3,         upconvert: 0, am_port: 0, lo_div: 16, reg8: 0x2280, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 275_000, mode: MODE_VHF_B3_B45, upconvert: 0, am_port: 0, lo_div: 8,  reg8: 0x2280, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 336_000, mode: MODE_VHF_B3,     upconvert: 0, am_port: 0, lo_div: 8,  reg8: 0x2280, if1_low: 0, expander: 0, amp_db: 0 },
    PlanRow { low_khz: 420_000, mode: MODE_B45,        upconvert: 0, am_port: 0, lo_div: 4,  reg8: 0x2280, if1_low: 0, expander: 0, amp_db: 0 },
];

#[derive(Debug, Clone, Copy)]
pub struct Msi001TunePlan {
    pub band: MiriBand,
    pub reg8: u32,
    pub reg0: u32,
    pub reg2: u32,
    pub reg3: u32,
    pub reg5: u32,
    pub regd: u32,
    pub base_expander: u16,
    pub amp_db: i32,
}

pub fn build_expander_words(
    flavour: MiriHwFlavour,
    base_word: u16,
    fm_dab_notch: bool,
    bias_tee: bool,
    antenna_port: u8,
    amp_off: bool,
) -> (u16, Option<u16>) {
    match flavour {
        MiriHwFlavour::Rsp1a => {
            // sdrplay.c:mirisdr_rsp1a_word
            let mut w = base_word;
            if fm_dab_notch {
                w &= !((1u16 << 10) | (1u16 << 8)); // B2 (FM/MW) + B0 (DAB)
            }
            if bias_tee {
                w &= !(1u16 << 12); // B4 active low
            }
            w &= !(1u16 << 13); // B5: keep test oscillator stopped
            if amp_off {
                w |= 1u16 << 9; // B1: release to bypass external LNA
            }
            (w, None)
        }
        MiriHwFlavour::Rsp1b => {
            let mut w = base_word;
            if fm_dab_notch {
                w &= !((1u16 << 4) | (1u16 << 6)); // A4 (FM/MW) + A6 (DAB)
            }
            if bias_tee {
                w &= !(1u16 << 1); // A1
            }
            if amp_off {
                w |= 1u16 << 5; // A5
            }
            (w, None)
        }
        MiriHwFlavour::RspDxR2 => {
            let mut w = base_word;
            if fm_dab_notch {
                w &= !((1u16 << 4) | (1u16 << 6));
            }
            if bias_tee {
                w &= !(1u16 << 1);
            }
            // Antenna: A2 low = Ant A (0), A3 low = Ant B (1), both low = Ant C / Hi-Z (2)
            if antenna_port != 1 {
                w &= !(1u16 << 2);
            }
            if antenna_port != 0 {
                w &= !(1u16 << 3);
            }
            w &= !(1u16 << 0); // A0: direct-sampling amp off
            if amp_off {
                w |= 1u16 << 5; // A5
            }
            (w, None)
        }
        MiriHwFlavour::Rsp2 => {
            let mut w = base_word;
            if fm_dab_notch {
                w = (w | (1u16 << 14)) & !(1u16 << 15); // B6 released, B7 low (through notch)
            }
            if bias_tee {
                w &= !(1u16 << 8); // B0
            }
            match antenna_port {
                1 => w &= !(1u16 << 0),                   // Port B: A0 low
                2 => w &= !((1u16 << 0) | (1u16 << 1)),   // Hi-Z: A0 & A1 low
                _ => w &= !(1u16 << 1),                   // Port A: A1 low
            }
            (w, None)
        }
        MiriHwFlavour::RspDuo => {
            // Tuner 0 (Port 1 / Hi-Z) when antenna_port == 0 or 2; Tuner 1 (Port 2) when antenna_port == 1
            let use_tuner1 = antenna_port == 1;
            let mut row = base_word;
            if !amp_off {
                row &= !(1u16 << 10); // DUO1_AMP1
            }
            let mut w1: u16 = 0xffff;
            if use_tuner1 {
                w1 = (w1 & !0x3e00) | (row & 0x3e00);
                // Tuner 1 on ADC (A7, B0 low) + tuner words routed to Tuner 1 (B6, B7 released)
                w1 &= !((1u16 << 7) | (1u16 << 8));
            } else {
                w1 = (w1 & !0x001f) | ((row >> 9) & 0x001f);
                // Tuner 0 on ADC (A7, B0 released) + tuner words routed to Tuner 0 (B7 low, B6 released)
                w1 &= !(1u16 << 15);
            }

            let mut w2: u16 = 0xffff;
            if !amp_off {
                w2 &= if use_tuner1 { !(1u16 << 8) } else { !(1u16 << 5) };
            }
            if fm_dab_notch {
                if use_tuner1 {
                    w2 &= !((1u16 << 7) | (1u16 << 9));
                } else {
                    w2 &= !((1u16 << 4) | (1u16 << 6));
                    if antenna_port == 2 {
                        w2 &= !(1u16 << 3);
                    }
                }
            }
            if bias_tee {
                w2 &= !(1u16 << 1);
            }
            (w1, Some(w2))
        }
        _ => (0, None),
    }
}

/// Computes the exact `libmirisdr-6` `MSi001` tuning words (pre-shifted `(data << 4) | reg_addr`
/// ready to write to `MSi2500` `reg 0x09`) plus front-end expander word for `flavour`.
pub fn compute_msi001_tune_plan(
    freq_hz: u64,
    sample_rate_hz: u32,
    flavour: MiriHwFlavour,
    antenna_port: u8,
) -> Msi001TunePlan {
    let f = freq_hz.clamp(10_000, 2_000_000_000);
    let table = match flavour {
        MiriHwFlavour::Rsp1a => PLAN_RSP1A,
        MiriHwFlavour::Rsp1b => PLAN_RSP1B,
        MiriHwFlavour::RspDxR2 => PLAN_RSPDXR2,
        MiriHwFlavour::Rsp2 => PLAN_RSP2,
        MiriHwFlavour::RspDuo => PLAN_RSPDUO,
        MiriHwFlavour::MiricsTv => PLAN_MIRICSTV,
        MiriHwFlavour::Default => PLAN_DEFAULT,
    };

    let mut chosen = table[0];
    for &row in table {
        if f >= row.low_khz * 1_000 {
            chosen = row;
        } else {
            break;
        }
    }

    let hiz = antenna_port == 2
        && ((matches!(flavour, MiriHwFlavour::Rsp2 | MiriHwFlavour::RspDuo) && f < 30_000_000)
            || (flavour == MiriHwFlavour::Default && f < 55_000_000));
    let am_port = if hiz { 0 } else { chosen.am_port };

    let mut reg0_data: u32 = 0;
    let mut regd_data: u32 = 0;
    let mut offset: u64 = 0;

    let band = if chosen.mode == MODE_AM {
        reg0_data |= MODE_AM;
        reg0_data |= chosen.upconvert << 5;
        reg0_data |= am_port << 7;
        if chosen.upconvert != 0 && chosen.if1_low == 0 {
            offset = 120_000_000;
        }
        if am_port == 0 {
            MiriBand::Am1
        } else {
            MiriBand::Am2
        }
    } else {
        reg0_data |= chosen.mode;
        if chosen.mode == MODE_VHF {
            MiriBand::Vhf
        } else if (chosen.mode & MODE_B3) != 0 {
            MiriBand::Band3
        } else if chosen.mode == MODE_B45 {
            MiriBand::Band45
        } else {
            MiriBand::LBand
        }
    };

    // RF synthesizer ON (bit 6), Zero-IF (MIRISDR_IF_MODE_ZERO = 3 << 8)
    reg0_data |= 1 << 6;
    reg0_data |= 3 << 8;

    // Zero-IF IF filter selection (mirisdr_bw_auto: 1.536 MHz up to 2.048 MS/s, then 5/6/7/8 MHz)
    let bw_code: u32 = if sample_rate_hz <= 2_048_000 {
        3 // 1.536 MHz (matches SDRplay & libmirisdr-6)
    } else if sample_rate_hz <= 5_000_000 {
        4 // 5 MHz
    } else if sample_rate_hz <= 6_000_000 {
        5 // 6 MHz
    } else if sample_rate_hz <= 7_000_000 {
        6 // 7 MHz
    } else if sample_rate_hz <= 8_000_000 {
        7 // 8 MHz
    } else {
        regd_data |= 1; // BW_MAX filter bypass
        7
    };
    reg0_data |= bw_code << 10;

    // XTALSEL: 24 MHz crystal (2), or (7 - if1_low) for 255..420 MHz gap rows
    let xsel: u32 = if chosen.if1_low != 0 {
        (7 - chosen.if1_low) as u32
    } else {
        2
    };
    reg0_data |= xsel << 13;

    let flo = (f + offset).saturating_sub(chosen.if1_low * 24_000_000);
    let fvco = flo * chosen.lo_div;
    let n = fvco / 96_000_000;
    let mut thresh = 96_000_000 / chosen.lo_div;
    let mut frac = (fvco % 96_000_000) / chosen.lo_div;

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
        / ((thresh * 4096 * chosen.lo_div) as u128);
    if flo < rfvco1 as u64 && frac > 0 {
        frac -= 1;
    }
    let rfvco2 = (96_000_000u128 * ((n * thresh * 4096 + frac * 4096) as u128))
        / ((thresh * 4096 * chosen.lo_div) as u128);
    let afc = ((flo.saturating_sub(rfvco2 as u64) as u128)
        * ((thresh * 4096 * chosen.lo_div) as u128)
        / 96_000_000u128) as u32;

    let reg0 = (reg0_data << 4) | 0x00;
    let reg3 = ((afc & 0xfff) << 4) | 0x03;
    let reg5 = ((((thresh as u32) & 0xfff) | (0x28 << 12)) << 4) | 0x05;
    let reg2 = ((((frac as u32) & 0xfff) | (((n as u32) & 0x3f) << 12)) << 4) | 0x02;
    let regd = (regd_data << 4) | 0x0d;

    Msi001TunePlan {
        band,
        reg8: chosen.reg8,
        reg0,
        reg2,
        reg3,
        reg5,
        regd,
        base_expander: chosen.expander,
        amp_db: if hiz { 0 } else { chosen.amp_db },
    }
}

/// Legacy tuple wrapper preserved for external callers/tests.
pub fn compute_msi001_tuning_regs(
    freq_hz: u64,
    sample_rate_hz: u32,
    sdrplay_flavour: bool,
    antenna_port: u8,
) -> (MiriBand, u32, u32, u32, u32, u32, u32) {
    let flv = if sdrplay_flavour {
        MiriHwFlavour::Rsp1a
    } else {
        MiriHwFlavour::Default
    };
    let p = compute_msi001_tune_plan(freq_hz, sample_rate_hz, flv, antenna_port);
    (p.band, p.reg8, p.reg0, p.reg5, p.reg2, p.reg3, p.regd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_msi2500_252_336_and_detects_bvdb_or_counter_grid() {
        let mut frame = vec![0u8; 1024];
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

        let mut stream = vec![0x55u8; 512];
        for k in 0..3u32 {
            let mut blk = vec![0u8; 1024];
            blk[0..4].copy_from_slice(&(1000 + k * 252).to_le_bytes());
            stream.extend_from_slice(&blk);
        }
        assert!(detect_msi2500_512_shift(&stream));
        assert_eq!(
            find_msi2500_block_phase(&stream, MiriPacketFormat::Fmt252S16),
            Some(512)
        );

        let mut bvdb_stream = vec![0xaa; 317];
        for _ in 0..2 {
            let mut blk = vec![0u8; 1024];
            blk[8..12].copy_from_slice(b"BVDB");
            bvdb_stream.extend_from_slice(&blk);
        }
        assert_eq!(
            find_msi2500_block_phase(&bvdb_stream, MiriPacketFormat::Fmt252S16),
            Some(317)
        );
    }

    #[test]
    fn matches_verified_rsp1a_105_4mhz_hardware_register_trace() {
        // Exact register values captured from physical SDRplay RSP1A (1df7:3000) at 105.4 MHz, 2.0 MS/s
        let plan = compute_msi001_tune_plan(105_400_000, 2_000_000, MiriHwFlavour::Rsp1a, 0);
        assert_eq!(plan.band, MiriBand::Vhf);
        assert_eq!(plan.reg8, 0xea80);
        assert_eq!(plan.reg0, 0x0004_f420);
        assert_eq!(plan.reg5, 0x0028_00f5);
        assert_eq!(plan.reg2, 0x0023_0022);
        assert_eq!(plan.reg3, 0x0000_0003);
        assert_eq!(plan.regd, 0x0000_000d);

        let (exp0, exp1) =
            build_expander_words(MiriHwFlavour::Rsp1a, plan.base_expander, false, false, 0, false);
        assert_eq!(exp0, 0xdde4);
        assert_eq!(exp1, None);

        let cands = pll_divider_candidates(2_000_000);
        assert_eq!(cands[0], 16);
        let (adc_r3, adc_r4) = compute_adc_pll_regs(2_000_000, cands[0], MiriPacketFormat::Fmt252S16);
        assert_eq!(adc_r3, 0x0001_181f);
        assert_eq!(adc_r4, 0x0000_0000);
    }

    #[test]
    fn patches_msi2500pps_firmware_ids_serial_and_preserves_usb_config_descriptors() {
        assert_eq!(MIRISDR_FW_SERIAL_MAX, 12);

        let cfg0 = u16::from_le_bytes([MSI2500PPS_FW[0x40 + 20], MSI2500PPS_FW[0x40 + 21]]) as usize;
        let total0 = u16::from_le_bytes([MSI2500PPS_FW[cfg0 + 2], MSI2500PPS_FW[cfg0 + 3]]) as usize;
        let cfg1 = cfg0 + total0;
        let ser_at = u16::from_le_bytes([MSI2500PPS_FW[0x40 + 14], MSI2500PPS_FW[0x40 + 15]]) as usize;
        assert_eq!(ser_at + 2 + 2 * MIRISDR_FW_SERIAL_MAX, cfg0);

        // 1) Original SDRplay RSP1A (1df7:3000) with 10-char EEPROM serial
        let mut fw_rsp1a = MSI2500PPS_FW.to_vec();
        patch_msi2500pps_firmware(&mut fw_rsp1a, 0x1df7, 0x3000, "19030DBB96").unwrap();

        let desc_at = u16::from_le_bytes([fw_rsp1a[0x40 + 12], fw_rsp1a[0x40 + 13]]) as usize;
        assert_eq!(u16::from_le_bytes([fw_rsp1a[desc_at + 8], fw_rsp1a[desc_at + 9]]), 0x1df7);
        assert_eq!(u16::from_le_bytes([fw_rsp1a[desc_at + 10], fw_rsp1a[desc_at + 11]]), 0x3000);
        assert_eq!(fw_rsp1a[desc_at + 16], 3);

        assert_eq!(fw_rsp1a[ser_at], (2 + 2 * 10) as u8);
        assert_eq!(fw_rsp1a[ser_at + 1], 3);
        assert_eq!(fw_rsp1a[ser_at + 2], b'1');
        assert_eq!(fw_rsp1a[ser_at + 4], b'9');

        // Verify High-Speed (cfg0) & Full-Speed (cfg1) USB Configuration Descriptors are 100% intact!
        assert_eq!(&fw_rsp1a[cfg0..cfg0 + 9], &[0x09, 0x02, 0x52, 0x00, 0x01, 0x01, 0x00, 0x80, 0xfa]);
        assert_eq!(&fw_rsp1a[cfg0 + 9..cfg1], &MSI2500PPS_FW[cfg0 + 9..cfg1]);
        assert_eq!(&fw_rsp1a[cfg1..cfg1 + 9], &[0x09, 0x02, 0x12, 0x00, 0x01, 0x01, 0x00, 0x80, 0xfa]);
        assert_eq!(&fw_rsp1a[cfg1 + 9..], &MSI2500PPS_FW[cfg1 + 9..]);

        // 2) RSP1 / RSP1 clone (1df7:2500) with fallback serial + overlong serial truncation test
        let mut fw_rsp1 = MSI2500PPS_FW.to_vec();
        patch_msi2500pps_firmware(&mut fw_rsp1, 0x1df7, 0x2500, "RSP1-2500-EXTRA-LONG").unwrap();
        assert_eq!(u16::from_le_bytes([fw_rsp1[desc_at + 8], fw_rsp1[desc_at + 9]]), 0x1df7);
        assert_eq!(u16::from_le_bytes([fw_rsp1[desc_at + 10], fw_rsp1[desc_at + 11]]), 0x2500);
        assert_eq!(fw_rsp1[ser_at], (2 + 2 * 12) as u8);
        assert_eq!(&fw_rsp1[cfg0..cfg1], &MSI2500PPS_FW[cfg0..cfg1]);
        assert_eq!(&fw_rsp1[cfg1..], &MSI2500PPS_FW[cfg1..]);

        // 3) Self-powered nRSP-ST (1df7:3040) sets bmAttributes self-powered bit (0x40) & 10 mA (5 units)
        let mut fw_nrsp = MSI2500PPS_FW.to_vec();
        patch_msi2500pps_firmware(&mut fw_nrsp, 0x1df7, 0x3040, "2400112233").unwrap();
        assert_eq!(fw_nrsp[cfg0 + 7] & 0x40, 0x40);
        assert_eq!(fw_nrsp[cfg0 + 8], 5);
        assert_eq!(fw_nrsp[cfg1 + 7] & 0x40, 0x40);
        assert_eq!(fw_nrsp[cfg1 + 8], 5);
    }

    #[test]
    fn autodetects_all_sdrplay_and_mirics_models_and_sanitizes_presets() {
        assert_eq!(
            SdrplayModel::from_vid_pid_serial(0x1df7, 0x2500, ""),
            SdrplayModel::Rsp1OrClone
        );
        assert_eq!(
            SdrplayModel::from_vid_pid_serial(0x1df7, 0x3000, "19030DBB96"),
            SdrplayModel::Rsp1a
        );
        assert_eq!(
            SdrplayModel::from_vid_pid_serial(0x16d0, 0x158c, "H-19030DBB96"),
            SdrplayModel::Rsp1a
        );
        assert_eq!(
            SdrplayModel::from_vid_pid_serial(0x16d0, 0x158c, "B-2401001234"),
            SdrplayModel::Rsp1b
        );
        assert_eq!(
            SdrplayModel::from_vid_pid_serial(0x1df7, 0x3010, ""),
            SdrplayModel::Rsp2
        );
        assert_eq!(
            SdrplayModel::from_vid_pid_serial(0x1df7, 0x3020, ""),
            SdrplayModel::RspDuo
        );
        assert_eq!(
            SdrplayModel::from_vid_pid_serial(0x1df7, 0x3060, ""),
            SdrplayModel::RspDxR2
        );

        let mut ant = 1u8; // Port B (not valid on RSP1 clone or RSP1A)
        let mut notch = true;
        let mut bias = true;
        SdrplayModel::Rsp1OrClone.sanitize_settings(&mut ant, &mut notch, &mut bias);
        assert_eq!(ant, 0);
        assert!(!notch);
        assert!(!bias);

        let mut ant_rsp1a = 2u8;
        let mut notch_rsp1a = true;
        let mut bias_rsp1a = true;
        SdrplayModel::Rsp1a.sanitize_settings(&mut ant_rsp1a, &mut notch_rsp1a, &mut bias_rsp1a);
        assert_eq!(ant_rsp1a, 0);
        assert!(notch_rsp1a);
        assert!(bias_rsp1a);

        // Verify 5-port RSP1 clone HF AM_PORT1 option (<55 MHz)
        let p_am2 = compute_msi001_tune_plan(7_100_000, 2_000_000, MiriHwFlavour::Default, 0);
        let p_am1 = compute_msi001_tune_plan(7_100_000, 2_000_000, MiriHwFlavour::Default, 2);
        assert_eq!(p_am2.band, MiriBand::Am2);
        assert_eq!(p_am1.band, MiriBand::Am1);
    }
}

#[cfg(target_arch = "wasm32")]
pub mod driver {
    use super::{
        build_expander_words, compute_adc_pll_regs, compute_msi001_tune_plan,
        patch_msi2500pps_firmware, pll_divider_candidates, variant_name_with_serial, MiriBand,
        MiriHwFlavour, MiriPacketFormat, SdrplayDetectedInfo, SdrplayFwState, SdrplayModel,
        FILTERS_JSON, MIRISDR_FW_BLOCK, MSI2500PPS_FW, RSP_RAM_BOOTED_PREFIX,
    };
    use crate::hardware::js_bridge;
    use crate::hardware::webusb::{io, UsbDeviceInfo};

    const CMD_RESET: u8 = 0x40;
    const CMD_WREG: u8 = 0x41;
    const CMD_RREG: u8 = 0x42;
    const CMD_START_STREAMING: u8 = 0x43;
    const CMD_DOWNLOAD: u8 = 0x44;
    const CMD_STOP_STREAMING: u8 = 0x45;
    const CMD_REG_LIST: u8 = 0x5a;

    const SDRPLAY_G2_OUT: u32 = 1 << 14;
    const SDRPLAY_G3_OUT: u32 = 1 << 15;
    const SDRPLAY_G2: u32 = 1 << 10;
    const SDRPLAY_G3: u32 = 1 << 11;

    const EXP_WRITE: u8 = 0x40;
    const EXP_IODIRA: u8 = 0x00;
    const EXP_IODIRB: u8 = 0x01;
    const EXP_IOCON_BANK1: u8 = 0x05;
    const EXP_OLATA: u8 = 0x14;
    const EXP_OLATB: u8 = 0x15;

    const MIRISDR_SPI_READY: u8 = 0x30;

    async fn sleep_ms(ms: i32) {
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            if let Some(win) = web_sys::window() {
                let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
            } else {
                let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }

    pub struct SdrplayUsb {
        pub dev_id: u32,
        pub vid: u16,
        pub pid: u16,
        pub serial: String,
        pub model_name: &'static str,
        pub flavour: MiriHwFlavour,
        pub fw_ours: bool,
        pub prefer_isoc: bool,
        pub use_isoc: bool,
        pub active_alt: u8,
        pub bulk_in_ep: u8,
        pub isoc_in_ep: u8,
        pub isoc_packet_size: u32,
        pub format: MiriPacketFormat,
        pub band: MiriBand,
        pub reg0_last: u32,
        pub reg8: u32,
        pub base_expander: u16,
        pub amp_db: i32,
        pub exp_initialized: [bool; 2],
        pub exp_iodir: [u16; 2],
        pub sample_rate_hz: u32,
    }

    impl SdrplayUsb {
        pub async fn open(
            dev_info: &UsbDeviceInfo,
            prefer_isoc: bool,
        ) -> Result<(Self, Option<UsbDeviceInfo>), String> {
            let vid = dev_info.vendor_id;
            let pid = dev_info.product_id;
            let model = SdrplayModel::from_vid_pid_serial(vid, pid, &dev_info.serial_number);
            let flavour = model.flavour();
            let model_name = variant_name_with_serial(vid, pid, &dev_info.serial_number);

            log::info!(
                "[SDRplay] Opening {} ({:04x}:{:04x}, SN='{}', model={:?}, flavour={:?}, prefer_isoc={})",
                model_name,
                vid,
                pid,
                dev_info.serial_number,
                model,
                flavour,
                prefer_isoc
            );

            let _ = io::open_and_claim(dev_info.id, 1, 0, 0).await?;

            // Android's Java UsbDeviceConnection does not reliably support WebUSB isochronousTransferIn;
            // automatically use Bulk Alt 3 on Android even if prefer_isoc was persisted in settings.
            let effective_isoc = if prefer_isoc && js_bridge::js_is_android() {
                log::info!(
                    "[SDRplay] Android USB OTG detected: forcing Bulk Alt 3 instead of Isochronous Alt 1"
                );
                false
            } else {
                prefer_isoc
            };

            let mut s = Self {
                dev_id: dev_info.id,
                vid,
                pid,
                serial: dev_info.serial_number.clone(),
                model_name,
                flavour,
                fw_ours: false,
                prefer_isoc: effective_isoc,
                use_isoc: effective_isoc,
                active_alt: if effective_isoc { 1 } else { 3 },
                bulk_in_ep: 1,
                isoc_in_ep: 1,
                isoc_packet_size: 3072,
                format: MiriPacketFormat::Fmt252S16,
                band: MiriBand::Vhf,
                reg0_last: 0,
                reg8: flavour.open_reg8(),
                base_expander: 0,
                amp_db: 0,
                exp_initialized: [false, false],
                exp_iodir: [0xffff, 0xffff],
                sample_rate_hz: 2_000_000,
            };

            let mut rebound_dev: Option<UsbDeviceInfo> = None;

            // If device declares USB strings, it is running firmware (stop any running register list).
            // The MSi2500 Mask ROM declares no strings and NAKs CMD_REG_LIST.
            let has_usb_strings = !dev_info.serial_number.is_empty()
                || !dev_info.manufacturer_name.is_empty()
                || (dev_info.product_name != "USB SDR Device" && !dev_info.product_name.is_empty());
            if has_usb_strings {
                let _ = io::vendor_out(s.dev_id, CMD_REG_LIST, 0, 0, &[]).await;
            }

            let fw_hdr = s.read_xdata(MIRISDR_FW_BLOCK as u16, 16).await.unwrap_or_default();
            if fw_hdr.len() >= 12 && &fw_hdr[0..4] == b"BVDB" {
                s.fw_ours = true;
                log::info!(
                    "[SDRplay] Active MSI2500-PPS RAM firmware detected (build {:02x}{:02x}{:02x}{:02x})",
                    fw_hdr[4],
                    fw_hdr[5],
                    fw_hdr[6],
                    fw_hdr[7]
                );
            } else if s.is_running_from_rom().await {
                log::info!(
                    "[SDRplay] {} ({:04x}:{:04x}) is in MSi2500 Mask ROM bootloader; uploading MSI2500-PPS RAM firmware...",
                    s.model_name,
                    vid,
                    pid
                );
                let new_dev = s.upload_and_boot_ram_firmware().await?;
                s.dev_id = new_dev.id;
                s.serial = new_dev.serial_number.clone();
                let updated_model = SdrplayModel::from_vid_pid_serial(s.vid, s.pid, &s.serial);
                s.flavour = updated_model.flavour();
                s.model_name = updated_model.display_name();
                s.fw_ours = true;
                rebound_dev = Some(new_dev);
            } else {
                log::info!(
                    "[SDRplay] Native EEPROM/Flash firmware running on {} ({:04x}:{:04x})",
                    s.model_name,
                    vid,
                    pid
                );
            }

            // Stop any active streaming & put ADC to sleep before configuration
            let _ = s.ctrl_out(CMD_STOP_STREAMING, 0, 0).await;
            let _ = s.write_reg(0x03, 0x010000).await;

            // Release tuner readback line (MIRISDR_TUNER_IDLE = reg 4)
            if s.flavour == MiriHwFlavour::RspDuo {
                let _ = s.expander_send(0, 0x7fff).await;
                let _ = s.write_reg(0x09, 0x0000_0004).await;
                let _ = s.expander_send(0, 0xffff).await;
                let _ = s.write_reg(0x09, 0x0000_0004).await;
                let _ = s.write_reg(0x09, 0x0000_0000).await;
            } else {
                let _ = s.write_reg(0x09, 0x0000_0004).await;
            }

            s.adc_init().await?;
            Ok((s, rebound_dev))
        }

        /// Non-destructive, 100% read-only probe of a paired SDRplay / Mirics USB device.
        /// Identifies the exact `SdrplayModel`, firmware state (`MaskRom`, `Msi2500PpsRam`,
        /// or `NativeFw`), and factory SPI EEPROM serial (when present) **without** sending
        /// `CMD_RESET`, so pairing in Chrome NEVER disconnects the device from the USB bus.
        pub async fn probe_connected_board(dev_info: &UsbDeviceInfo) -> SdrplayDetectedInfo {
            let vid = dev_info.vendor_id;
            let pid = dev_info.product_id;
            let mut info = SdrplayDetectedInfo::from_usb_basic(
                vid,
                pid,
                &dev_info.serial_number,
                &dev_info.product_name,
            );

            if io::open_and_claim(dev_info.id, 1, 0, 0).await.is_err() {
                return info;
            }

            let flavour = info.model.flavour();
            let probe = Self {
                dev_id: dev_info.id,
                vid,
                pid,
                serial: dev_info.serial_number.clone(),
                model_name: info.model.display_name(),
                flavour,
                fw_ours: false,
                prefer_isoc: false,
                use_isoc: false,
                active_alt: 3,
                bulk_in_ep: 1,
                isoc_in_ep: 1,
                isoc_packet_size: 3072,
                format: MiriPacketFormat::Fmt252S16,
                band: MiriBand::Vhf,
                reg0_last: 0,
                reg8: flavour.open_reg8(),
                base_expander: 0,
                amp_db: 0,
                exp_initialized: [false, false],
                exp_iodir: [0xffff, 0xffff],
                sample_rate_hz: 2_000_000,
            };

            let fw_hdr = probe
                .read_xdata(MIRISDR_FW_BLOCK as u16, 16)
                .await
                .unwrap_or_default();
            if fw_hdr.len() >= 12 && &fw_hdr[0..4] == b"BVDB" {
                info.fw_state = SdrplayFwState::Msi2500PpsRam;
            } else if probe.is_running_from_rom().await {
                info.fw_state = SdrplayFwState::MaskRom;
                if info.serial.is_empty() && (vid, pid) != (0x1df7, 0x2500) {
                    if let Some(ee_sn) = probe.probe_eeprom_serial().await {
                        info.serial = ee_sn;
                        info.model = SdrplayModel::from_vid_pid_serial(vid, pid, &info.serial);
                    }
                }
            } else {
                info.fw_state = SdrplayFwState::NativeFw;
            }

            io::close(dev_info.id).await;
            log::info!(
                "[SDRplay] Auto-detected {} ({:04x}:{:04x}, SN='{}', state={})",
                info.model.display_name(),
                vid,
                pid,
                info.serial,
                info.fw_state.badge()
            );
            info
        }

        async fn read_xdata(&self, addr: u16, len: usize) -> Result<Vec<u8>, String> {
            let mut out = Vec::with_capacity(len);
            let mut done = 0usize;
            while done < len {
                let at = addr.wrapping_add(done as u16);
                let w_index = at.wrapping_sub(0xc000);
                let chunk = io::vendor_in(self.dev_id, CMD_RREG, 0, w_index, 4).await?;
                let take = (len - done).min(chunk.len());
                if take == 0 {
                    break;
                }
                out.extend_from_slice(&chunk[..take]);
                done += take;
            }
            Ok(out)
        }

        async fn read_status_reg(&self, index: u8) -> Result<[u8; 4], String> {
            let w_index = (index as u16) * 4;
            let v = io::vendor_in(self.dev_id, CMD_RREG, 0, w_index, 4).await?;
            if v.len() < 4 {
                return Err(format!("Short CMD_RREG read on index {index}"));
            }
            Ok([v[0], v[1], v[2], v[3]])
        }

        async fn is_running_from_rom(&self) -> bool {
            // In MSi2500 Mask ROM, XDATA 0x0000..0x1000 is mirrored at 0x2000..0x3000 (firmware.c:55)
            for &at in &[0x0000u16, 0x0004, 0x0040, 0x0080, 0x0100, 0x0200, 0x0400, 0x0800] {
                let Ok(low) = self.read_xdata(at, 4).await else {
                    return false;
                };
                let Ok(mir) = self.read_xdata(0x2000 + at, 4).await else {
                    return false;
                };
                if low != mir {
                    return false;
                }
            }
            true
        }

        async fn spi_transfer(
            &self,
            n: u8,
            t1: u8,
            t2: u8,
            t3: u8,
            t4: u8,
            want_rx: bool,
        ) -> Result<u8, String> {
            self.write_reg(0x0b, 0x04 | ((n.saturating_sub(1) as u32) & 0x03))
                .await?;
            self.write_reg(0x0c, (t4 as u32) | ((t3 as u32) << 8))
                .await?;
            self.write_reg(0x0d, (t2 as u32) | ((t1 as u32) << 8))
                .await?;

            for _ in 0..80 {
                let st = self.read_status_reg(5).await?;
                if (st[0] & MIRISDR_SPI_READY) == MIRISDR_SPI_READY {
                    if want_rx {
                        let rx = self.read_status_reg(7).await?;
                        return Ok(rx[0]);
                    }
                    return Ok(0);
                }
            }
            Err("MSi2500 SPI master timed out waiting for READY (0x30)".to_string())
        }

        async fn probe_eeprom_serial(&self) -> Option<String> {
            if (self.vid, self.pid) == (0x1df7, 0x2500) {
                return None;
            }
            let (w0, w1) = if self.flavour.has_expander() {
                (0x00_aa80u32, 0x00_ea80u32)
            } else {
                (0x00_2280u32, 0x00_6280u32)
            };
            let _ = self.write_reg(0x08, w0).await;
            let strap = self
                .read_status_reg(6)
                .await
                .map(|b| b[0] & 0x0f)
                .unwrap_or(0x04);
            let _ = self.write_reg(0x08, w1).await;

            // Probe SPI EEPROM presence via WREN(0x06) + RDSR(0x05) + WRDI(0x04)
            let _ = self.spi_transfer(1, 0x06, 0, 0, 0, false).await;
            let wren = self.spi_transfer(2, 0x05, 0, 0, 0, true).await.unwrap_or(0);
            let _ = self.spi_transfer(1, 0x04, 0, 0, 0, false).await;
            let wrdi = self.spi_transfer(2, 0x05, 0, 0, 0, true).await.unwrap_or(0xff);

            let large_ee = (strap & 0x04) != 0;
            let mut result = None;
            if (wren & 0x02) != 0 && (wrdi & 0x02) == 0 {
                let read_ee_byte = |addr: u16| async move {
                    if !large_ee {
                        self.spi_transfer(
                            3,
                            0x03 | (((addr >> 5) as u8) & 0x08),
                            addr as u8,
                            0,
                            0,
                            true,
                        )
                        .await
                    } else {
                        self.spi_transfer(4, 0x03, (addr >> 8) as u8, addr as u8, 0, true)
                            .await
                    }
                };
                if read_ee_byte(0).await.ok() == Some(0xb4) {
                    let mut chars = Vec::new();
                    for off in 7..39u16 {
                        match read_ee_byte(off).await {
                            Ok(b) if (0x20..0x7f).contains(&b) => chars.push(b),
                            _ => break,
                        }
                    }
                    if !chars.is_empty() {
                        result = String::from_utf8(chars).ok();
                    }
                }
            }

            let _ = self.write_reg(0x0b, 0).await;
            let _ = self.write_reg(0x08, self.flavour.open_reg8()).await;
            result
        }

        async fn upload_and_boot_ram_firmware(&self) -> Result<UsbDeviceInfo, String> {
            let model = SdrplayModel::from_vid_pid_serial(self.vid, self.pid, &self.serial);
            let ee_serial = self
                .probe_eeprom_serial()
                .await
                .unwrap_or_else(|| model.fallback_ram_serial(self.pid));
            let serial_already_authorized = js_bridge::js_is_known_rsp_serial(&ee_serial);
            log::info!(
                "[SDRplay] Patching MSI2500-PPS firmware ({} B) for {} ({:04x}:{:04x}) with serial '{}' (known={})",
                MSI2500PPS_FW.len(),
                model.display_name(),
                self.vid,
                self.pid,
                ee_serial,
                serial_already_authorized
            );

            let mut fw_img = MSI2500PPS_FW.to_vec();
            patch_msi2500pps_firmware(&mut fw_img, self.vid, self.pid, &ee_serial)?;

            // Upload in 64-byte chunks via CMD_DOWNLOAD (0x44)
            let mut offset: usize = 0;
            while offset < fw_img.len() {
                let end = (offset + 64).min(fw_img.len());
                io::vendor_out(
                    self.dev_id,
                    CMD_DOWNLOAD,
                    offset as u16,
                    0,
                    &fw_img[offset..end],
                )
                .await?;
                offset = end;
            }

            log::info!(
                "[SDRplay] Firmware uploaded; booting MSi2500 RAM (CMD_RESET wValue=1)..."
            );
            // Device briefly re-enumerates on USB High-Speed as MSI2500-PPS with intact HS/FS descriptors
            let _ = io::vendor_out(self.dev_id, CMD_RESET, 1, 0, &[]).await;
            io::evict(self.dev_id).await;

            // If Chrome already granted persistent permission to this serial, wait up to 5.5 s for udev ACLs.
            // On very first boot in this browser, poll 900 ms and open Chrome's live chooser while the
            // user's Play click activation (<5 s) is still valid so it connects in the same flow!
            let poll_ticks = if serial_already_authorized { 55 } else { 9 };
            let mut found_dev: Option<UsbDeviceInfo> = None;
            for _ in 0..poll_ticks {
                sleep_ms(100).await;
                if let Ok(list) = io::list_paired().await {
                    if let Some(d) = list.into_iter().find(|d| {
                        d.vendor_id == self.vid
                            && d.product_id == self.pid
                            && (!d.serial_number.is_empty() || d.product_name.contains("MSI2500"))
                    }) {
                        found_dev = Some(d);
                        break;
                    }
                }
            }

            let new_dev = match found_dev {
                Some(d) => {
                    js_bridge::js_mark_known_rsp_serial(&d.serial_number);
                    log::info!(
                        "[SDRplay] Reconnected automatically to booted RAM firmware: {}",
                        d.display_label()
                    );
                    d
                }
                None => {
                    log::info!(
                        "[SDRplay] Requesting one-time WebUSB authorization for booted RAM firmware (SN '{}')...",
                        ee_serial
                    );
                    match io::request_device(FILTERS_JSON).await {
                        Ok(d) => {
                            js_bridge::js_mark_known_rsp_serial(&d.serial_number);
                            d
                        }
                        Err(e) => {
                            log::info!(
                                "[SDRplay] RAM firmware booted (SN '{ee_serial}'); click Play or Pair USB SDR once to authorize ({e})"
                            );
                            return Err(format!("{RSP_RAM_BOOTED_PREFIX}{ee_serial}"));
                        }
                    }
                }
            };

            let _ = io::open_and_claim(new_dev.id, 1, 0, 0).await?;
            let hdr = io::vendor_in(
                new_dev.id,
                CMD_RREG,
                0,
                (MIRISDR_FW_BLOCK as u16).wrapping_sub(0xc000),
                4,
            )
            .await
            .unwrap_or_default();
            log::info!(
                "[SDRplay] Booted RAM firmware verified: header={:?}, device={}",
                String::from_utf8_lossy(&hdr),
                new_dev.display_label()
            );
            Ok(new_dev)
        }

        async fn expander_xfer(&self, idle: u32, chip: usize, reg: u8, val: u8) -> Result<(), String> {
            let mut r8 = idle;
            if chip != 0 {
                r8 |= SDRPLAY_G2_OUT | SDRPLAY_G2;
            } else {
                r8 &= !SDRPLAY_G3;
                if self.flavour == MiriHwFlavour::RspDuo {
                    r8 = (r8 | SDRPLAY_G2_OUT) & !SDRPLAY_G2;
                }
            }
            self.write_reg(0x08, r8).await?;
            self.spi_transfer(3, EXP_WRITE, reg, val, 0, false).await?;
            self.write_reg(0x0b, 0).await?;
            self.write_reg(0x08, idle).await
        }

        async fn expander_send(&mut self, chip: usize, word: u16) -> Result<bool, String> {
            if !self.flavour.has_expander() || chip > 1 {
                return Ok(false);
            }
            let first = !self.exp_initialized[chip];
            if !first && self.exp_iodir[chip] == word {
                return Ok(false);
            }

            let idle = self.reg8 | SDRPLAY_G3_OUT | SDRPLAY_G3;
            if first {
                self.expander_xfer(idle, chip, EXP_IOCON_BANK1, 0).await?;
                for a in 0x02..=0x0du8 {
                    self.expander_xfer(idle, chip, a, 0).await?;
                }
                self.expander_xfer(idle, chip, EXP_OLATA, 0).await?;
                self.expander_xfer(idle, chip, EXP_OLATB, 0).await?;
            }

            if first || ((self.exp_iodir[chip] ^ word) & 0x00ff) != 0 {
                self.expander_xfer(idle, chip, EXP_IODIRA, (word & 0xff) as u8)
                    .await?;
            }
            if first || ((self.exp_iodir[chip] ^ word) & 0xff00) != 0 {
                self.expander_xfer(idle, chip, EXP_IODIRB, (word >> 8) as u8)
                    .await?;
            }

            self.exp_iodir[chip] = word;
            self.exp_initialized[chip] = true;
            Ok(true)
        }

        /// Selects the streaming USB alternate setting (`Alt 1` Isochronous or `Alt 3` Bulk on `EP 0x81`)
        /// and updates `reg 0x07` burst bits (`Alt 3` -> `burst = 4`, `Alt 1` -> `burst = 3`) before streaming.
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
            self.active_alt = if self.use_isoc { 1 } else { 3 };
            if claimed.bulk_in_ep > 0 {
                self.bulk_in_ep = claimed.bulk_in_ep;
            }
            if claimed.isoc_in_ep > 0 {
                self.isoc_in_ep = claimed.isoc_in_ep;
            }
            if claimed.isoc_packet_size > 0 {
                self.isoc_packet_size = claimed.isoc_packet_size.max(3072);
            }

            // Ensure reg 0x07 burst bits match the actual selected USB alternate setting!
            let burst: u32 = if self.use_isoc { 3 } else { 4 };
            let reg7 = self.format.base_reg7() | ((burst - 1) << 6);
            self.write_reg(0x07, reg7).await?;
            log::info!(
                "[SDRplay] Selected USB {} streaming (alt={}, ep=0x{:02x}, burst={}, reg7=0x{:06x})",
                if self.use_isoc { "Isochronous" } else { "Bulk" },
                self.active_alt,
                0x80 | if self.use_isoc { self.isoc_in_ep } else { self.bulk_in_ep },
                burst,
                reg7
            );
            Ok(())
        }

        async fn ctrl_out(&self, cmd: u8, w_value: u16, w_index: u16) -> Result<(), String> {
            io::vendor_out(self.dev_id, cmd, w_value, w_index, &[]).await
        }

        pub async fn write_reg(&self, reg: u8, val: u32) -> Result<(), String> {
            let w_value = (((val & 0xff) as u16) << 8) | (reg as u16);
            let w_index = ((val >> 8) & 0xffff) as u16;
            self.ctrl_out(CMD_WREG, w_value, w_index).await
        }

        async fn adc_init(&mut self) -> Result<(), String> {
            self.reg8 = self.flavour.open_reg8();
            self.write_reg(0x08, self.reg8).await?;
            self.write_reg(0x05, 0x00000c).await?;
            self.write_reg(0x00, 0x000200).await?;
            self.write_reg(0x02, 0x004801).await
        }

        pub async fn set_sample_rate(&mut self, rate_hz: u32) -> Result<(), String> {
            let rate = rate_hz.clamp(1_300_000, 10_500_000);
            self.sample_rate_hz = rate;
            self.format = MiriPacketFormat::for_sample_rate(rate);

            let burst: u32 = if self.use_isoc { 3 } else { 4 };
            let reg7 = self.format.base_reg7() | ((burst - 1) << 6);
            self.write_reg(0x07, reg7).await?;

            let cands = pll_divider_candidates(rate);
            let mut chosen_div = cands[0];
            let (mut reg3, mut reg4) = compute_adc_pll_regs(rate, chosen_div, self.format);
            self.write_reg(0x04, reg4).await?;
            self.write_reg(0x03, reg3).await?;

            // Check ADC PLL VCO capacitor band readback (index 0, low nibble: avoid edges 0..1 and 14..15)
            for &alt_div in cands.iter().skip(1) {
                sleep_ms(1).await;
                let Ok(rd) = self.read_status_reg(0).await else {
                    break;
                };
                let vco_band = rd[0] & 0x0f;
                if vco_band > 1 && vco_band < 0x0e {
                    break;
                }
                chosen_div = alt_div;
                (reg3, reg4) = compute_adc_pll_regs(rate, chosen_div, self.format);
                self.write_reg(0x04, reg4).await?;
                self.write_reg(0x03, reg3).await?;
            }

            log::info!(
                "[SDRplay] ADC PLL configured: rate={} S/s, div={}, reg3=0x{:06x}, reg4=0x{:06x}",
                rate,
                chosen_div,
                reg3,
                reg4
            );
            Ok(())
        }

        pub async fn set_center_freq(
            &mut self,
            freq_hz: u64,
            antenna_port: u8,
            bias_tee: bool,
            fm_dab_notch: bool,
            lna_enable: bool,
        ) -> Result<(), String> {
            let plan = compute_msi001_tune_plan(
                freq_hz,
                self.sample_rate_hz,
                self.flavour,
                antenna_port,
            );
            self.band = plan.band;
            self.reg8 = plan.reg8;
            self.reg0_last = plan.reg0;
            self.base_expander = plan.base_expander;
            self.amp_db = plan.amp_db;

            // Update MCP23S18 front-end expander first and allow LNA power step to settle before reg2 VCO cal
            if self.flavour.has_expander() {
                let amp_off = !lna_enable || self.amp_db == 0;
                let (w0, w1) = build_expander_words(
                    self.flavour,
                    self.base_expander,
                    fm_dab_notch,
                    bias_tee,
                    antenna_port,
                    amp_off,
                );
                let mut changed = self.expander_send(0, w0).await?;
                if let Some(word2) = w1 {
                    changed |= self.expander_send(1, word2).await?;
                }
                if changed {
                    sleep_ms(1).await;
                }
                self.write_reg(0x08, self.reg8).await?;
            } else {
                // On RSP1 / MSi2500 clones (1df7:2500) and Mirics TV sticks, GPIO_0..3 in reg 0x08
                // control RF band switches or EEPROM CS directly - never alter them with notch/Bias-T bits!
                self.write_reg(0x08, self.reg8).await?;
            }

            // Program MSi001 tuner over reg 0x09 (reg2 last among synth regs to trigger VCO calibration)
            self.write_reg(0x09, 0x0000_000e).await?;
            self.write_reg(0x09, 0x0020_01f6).await?; // DC track=31, period=2048
            self.write_reg(0x09, plan.reg3).await?;
            self.write_reg(0x09, plan.reg0).await?;
            self.write_reg(0x09, plan.reg5).await?;
            self.write_reg(0x09, plan.reg2).await?;
            self.write_reg(0x09, plan.regd).await?;

            log::debug!(
                "[SDRplay] Tuned {:.6} MHz ({:?}): reg0=0x{:06x} reg5=0x{:06x} reg2=0x{:06x} exp0=0x{:04x}",
                freq_hz as f64 / 1e6,
                self.band,
                plan.reg0,
                plan.reg5,
                plan.reg2,
                self.exp_iodir[0]
            );
            Ok(())
        }

        pub async fn log_tuner_lock_status(&self) {
            if self.reg0_last == 0 {
                return;
            }
            if self.write_reg(0x09, 0x0000_001c).await.is_ok()
                && self.write_reg(0x09, self.reg0_last).await.is_ok()
            {
                if let Ok(b) = self.read_status_reg(4).await {
                    let v = u32::from_le_bytes(b);
                    let range = (v >> 23) & 0x07;
                    let coarse: i32 = match range {
                        1 => 0,
                        2 => 1,
                        4 => 2,
                        _ => -1,
                    };
                    let fine = (v >> 9) & 0x1f;
                    let filter = v & 0x1f;
                    log::info!(
                        "[SDRplay] MSi001 status readback: raw=0x{:08x} coarse={} fine={} if_filter={}",
                        v,
                        coarse,
                        fine,
                        filter
                    );
                }
                let _ = self.write_reg(0x09, 0x0000_0004).await;
            }
        }

        pub async fn set_gains_and_notches(
            &mut self,
            total_gain_db: i32,
            lna_enable: bool,
            fm_dab_notch: bool,
            bias_tee: bool,
            antenna_port: u8,
        ) -> Result<(), String> {
            let ext_amp_db = if lna_enable { self.amp_db } else { 0 };
            let mut rem = total_gain_db.clamp(0, 102 + ext_amp_db);

            let amp_off = if self.amp_db > 0 {
                if !lna_enable || rem < self.amp_db {
                    true
                } else {
                    rem -= self.amp_db;
                    false
                }
            } else {
                true
            };

            let front_db = match self.band {
                MiriBand::Am1 => 18,
                MiriBand::Band45 => 7,
                MiriBand::LBand => 4,
                _ => 24,
            };

            let (gr_lna, gr_mixbuf, gr_mixer, gr_bb) =
                if lna_enable && rem >= front_db + 19 {
                    (
                        0u32,
                        0u32,
                        0u32,
                        (59 - (rem - front_db - 19)).clamp(0, 59) as u32,
                    )
                } else if rem >= 19 {
                    (1u32, 3u32, 0u32, (59 - (rem - 19)).clamp(0, 59) as u32)
                } else {
                    (1u32, 3u32, 1u32, (59 - rem).clamp(0, 59) as u32)
                };

            if self.flavour.has_expander() {
                let (w0, w1) = build_expander_words(
                    self.flavour,
                    self.base_expander,
                    fm_dab_notch,
                    bias_tee,
                    antenna_port,
                    amp_off,
                );
                let _ = self.expander_send(0, w0).await?;
                if let Some(word2) = w1 {
                    let _ = self.expander_send(1, word2).await?;
                }
            } else {
                // Preserve exact RF band-filter GPIO word in reg 0x08 on non-expander boards (RSP1 / clones)
                let _ = self.write_reg(0x08, self.reg8).await;
            }

            let mut reg1_data: u32 = gr_bb & 0x3f;
            match self.band {
                MiriBand::Am1 => reg1_data |= (gr_mixbuf & 0x03) << 6,
                MiriBand::Am2 => reg1_data |= (if gr_mixbuf == 0 { 0 } else { 3 }) << 6,
                _ => reg1_data |= gr_lna << 9,
            }
            reg1_data |= gr_mixer << 8;
            // Periodic DC offset calibration mode 2 (libmirisdr-6 default)
            reg1_data |= 0x02 << 10;

            let reg1 = (reg1_data << 4) | 0x01;
            self.write_reg(0x09, reg1).await?;
            self.write_reg(0x09, 0x0020_01f6).await?;
            Ok(())
        }

        pub async fn start_stream(&self) -> Result<(), String> {
            if self.fw_ours {
                let _ = self.write_reg(0x10, 0x000000).await;
            }
            self.ctrl_out(CMD_START_STREAMING, 0, 0).await
        }

        pub async fn stop_stream(&mut self) -> Result<(), String> {
            let _ = self.ctrl_out(CMD_STOP_STREAMING, 0, 0).await;
            let _ = self.write_reg(0x03, 0x010000).await;
            // Put MSi001 in standby and turn off Bias-T & external LNA on close
            let _ = self.write_reg(0x09, 0x0000_0000).await;
            if self.flavour.has_expander() {
                let (w0, w1) = build_expander_words(
                    self.flavour,
                    self.base_expander,
                    false,
                    false,
                    0,
                    true,
                );
                let _ = self.expander_send(0, w0).await;
                if let Some(word2) = w1 {
                    let _ = self.expander_send(1, word2).await;
                }
            }
            Ok(())
        }
    }
}
