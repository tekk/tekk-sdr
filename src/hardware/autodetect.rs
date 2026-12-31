//! Universal SDR hardware auto-detection, passive non-destructive board probing,
//! and per-model preset configuration across all supported TekkSDR receiver families:
//! - **RTL-SDR** (Blog V4 R828D, Blog V3, Nooelec NESDR, Terratec, KWorld, generic RTL2832U)
//! - **RX-888 / MkII / MkIII / SDDC** (cold-boot Cypress FX3 `04b4:00f3` & active SDDC `CMD_TESTFX3` model/FW readback)
//! - **SDRplay RSP / Mirics** (RSP1, RSP1A, RSP1B, RSP2/pro, RSPduo, RSPdx/R2, MSI2500-PPS, Mirics DVB-T)
//! - **Airspy R2 / Mini** (passive `AIRSPY_VERSION_STRING_READ` + `AIRSPY_GET_SAMPLERATES` distinguishing R2 vs Mini)
//! - **Airspy HF+ / Discovery** (passive `CMD_GET_VERSION_STRING` + `CMD_GET_SAMPLERATES` distinguishing Discovery 912k vs HF+ 768k)
//! - **HackRF One / Jawbreaker / rad1o** (passive `BOARD_ID_READ` + `VERSION_STRING_READ`)
//! - **ADALM-Pluto** (AD9363/AD9361 IIOD USB bulk descriptor recognition)
//! - **Nuand bladeRF 1.0 / 2.0 micro** (passive FX3 version + FPGA loaded status readback)
//! - **LimeSDR-USB / LimeSDR-Mini** (Cypress FX3 vs FTDI FT601 LMS7002M recognition)
//! - **FUNcube Dongle Pro / Pro+ & Stereo USB Audio IQ** (WebHID + USB composite VID:PID + WebAudio input matching for FCD, QDX, QMX, SoftRock, Peaberry, RS-HFIQ)

use serde::{Deserialize, Serialize};

use super::webusb::{
    airspy, airspyhf, bladerf, funcube, hackrf, limesdr, plutosdr, rtlsdr, rx888, sdrplay,
    UsbDeviceInfo,
};
use super::{AudioIqInputInfo, SourceKind, SourceSettings};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HidDeviceInfo {
    pub vendor_id: u16,
    pub product_id: u16,
    #[serde(default)]
    pub product_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedSdrDevice {
    pub usb_id: Option<u32>,
    pub kind: SourceKind,
    pub vid: u16,
    pub pid: u16,
    pub model_name: String,
    pub serial: String,
    pub state_badge: String,
    pub supported_rates_hz: Vec<u32>,
    pub recommended_rate_hz: u32,
    pub probed: bool,
    pub sdrplay_info: Option<sdrplay::SdrplayDetectedInfo>,
    pub audio_device_id: Option<String>,
}

impl DetectedSdrDevice {
    pub fn preset_key(&self) -> String {
        format!(
            "{:?}:{:04x}:{:04x}:{}:{}:{}",
            self.kind,
            self.vid,
            self.pid,
            self.model_name,
            self.serial,
            self.audio_device_id.as_deref().unwrap_or("")
        )
    }

    pub fn format_rate_label(rate_hz: u32) -> String {
        if rate_hz >= 1_000_000 {
            let m = rate_hz as f64 / 1_000_000.0;
            if (rate_hz % 10_000) == 0 {
                format!("{m:.2} MS/s")
            } else {
                format!("{m:.3} MS/s")
            }
        } else {
            format!("{} kS/s", rate_hz / 1_000)
        }
    }
}

/// Produces a clean, informative hardware name for any `UsbDeviceInfo` (even when the OS/udev
/// leaves `product_name` empty or generic `"USB SDR Device"`).
pub fn friendly_usb_base_name(dev: &UsbDeviceInfo) -> String {
    let vid = dev.vendor_id;
    let pid = dev.product_id;

    if sdrplay::matches_vid_pid(vid, pid) {
        let model_str = sdrplay::variant_name_with_serial(vid, pid, &dev.serial_number);
        return if dev.product_name.contains("MSI2500") {
            format!("{model_str} (RAM FW)")
        } else {
            model_str.to_string()
        };
    }

    if let Some(det) = detect_usb_basic(dev) {
        return det.model_name;
    }

    if dev.product_name.is_empty() || dev.product_name == "USB SDR Device" {
        "USB SDR Device".to_string()
    } else {
        dev.product_name.clone()
    }
}

fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    haystack.to_ascii_lowercase().contains(needle_lower)
}

fn classify_rtlsdr(dev: &UsbDeviceInfo) -> (&'static str, &'static str) {
    let combined = format!(
        "{} {} {}",
        dev.manufacturer_name, dev.product_name, dev.serial_number
    );
    if contains_ci(&combined, "v4") || contains_ci(&combined, "blog4") {
        ("RTL-SDR Blog V4", "RTL2832U + R828D HF/VHF/UHF Ready")
    } else if contains_ci(&combined, "rtlsdrblog") || contains_ci(&combined, "blog") {
        ("RTL-SDR Blog V3", "RTL2832U + R820T2 + Direct Sampling Ready")
    } else if contains_ci(&combined, "nooelec") || contains_ci(&combined, "nesdr") {
        ("Nooelec NESDR", "RTL2832U + R820T2 Ready")
    } else if dev.vendor_id == 0x0ccd {
        ("Terratec RTL-SDR", "RTL2832U USB Ready")
    } else if dev.vendor_id == 0x1b80 {
        ("RTL2832U DVB/SDR", "RTL2832U USB Ready")
    } else if (dev.vendor_id, dev.product_id) == (0x0bda, 0x2832) {
        ("Generic RTL2832U", "RTL2832U + R820T/E4000 Ready")
    } else {
        ("RTL-SDR (RTL2832U)", "RTL2832U + R820T2/R828D Ready")
    }
}

pub fn classify_airspy_rates_and_version(
    product_name: &str,
    serial: &str,
    fw_version: &str,
    rates: &[u32],
) -> (&'static str, u32) {
    let has_10m_or_2m5 = rates.contains(&10_000_000) || rates.contains(&2_500_000);
    let has_6m_or_3m = rates.contains(&6_000_000) || rates.contains(&3_000_000);
    if contains_ci(fw_version, "mini")
        || contains_ci(product_name, "mini")
        || (has_6m_or_3m && !has_10m_or_2m5)
    {
        let rec = if rates.contains(&3_000_000) || rates.is_empty() {
            3_000_000
        } else {
            *rates.last().unwrap_or(&3_000_000)
        };
        ("Airspy Mini", rec)
    } else if has_10m_or_2m5
        || contains_ci(fw_version, "nos")
        || contains_ci(product_name, "r2")
        || contains_ci(serial, "r2")
    {
        let rec = if rates.contains(&2_500_000) {
            2_500_000
        } else if rates.contains(&10_000_000) {
            10_000_000
        } else {
            2_500_000
        };
        ("Airspy R2", rec)
    } else {
        let rec = rates.iter().copied().min().unwrap_or(3_000_000);
        ("Airspy R2 / Mini", rec)
    }
}

pub fn classify_airspyhf_rates_and_version(
    product_name: &str,
    fw_version: &str,
    rates: &[u32],
) -> (&'static str, u32) {
    let is_discovery = rates.iter().any(|&r| r >= 900_000)
        || contains_ci(product_name, "discovery")
        || contains_ci(fw_version, "cd");
    let rec = if rates.contains(&768_000) || rates.is_empty() {
        768_000
    } else {
        rates[0]
    };
    if is_discovery {
        ("Airspy HF+ Discovery", rec)
    } else {
        ("Airspy HF+ / Dual Port", rec)
    }
}

pub fn hackrf_board_name(vid: u16, pid: u16, board_id: Option<u8>) -> &'static str {
    match board_id {
        Some(0) => "HackRF Jellybean",
        Some(1) => "HackRF Jawbreaker",
        Some(2) => "HackRF One",
        Some(3) => "CCC rad1o",
        Some(4) => "HackRF One (r9)",
        Some(5) => "HackRF Pro",
        _ => match (vid, pid) {
            (0x1d50, 0x604b) => "HackRF Jawbreaker",
            (0x1d50, 0xcc15) => "CCC rad1o",
            _ => "HackRF One",
        },
    }
}

/// Zero-touch USB descriptor classification (never opens or sends control transfers).
pub fn detect_usb_basic(dev: &UsbDeviceInfo) -> Option<DetectedSdrDevice> {
    let vid = dev.vendor_id;
    let pid = dev.product_id;
    let serial = dev.serial_number.trim().to_string();

    if rtlsdr::matches_vid_pid(vid, pid) {
        let (model, badge) = classify_rtlsdr(dev);
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::RtlSdrUsb,
            vid,
            pid,
            model_name: model.to_string(),
            serial,
            state_badge: badge.to_string(),
            supported_rates_hz: Vec::new(),
            recommended_rate_hz: 2_400_000,
            probed: true,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    if rx888::matches_vid_pid(vid, pid) {
        if rx888::is_fx3_bootloader(vid, pid) {
            return Some(DetectedSdrDevice {
                usb_id: Some(dev.id),
                kind: SourceKind::Rx888Usb,
                vid,
                pid,
                model_name: "RX-888 / SDDC (Cypress FX3)".to_string(),
                serial,
                state_badge: "FX3 Bootloader -> auto SDDC_FX3.img on Play".to_string(),
                supported_rates_hz: Vec::new(),
                recommended_rate_hz: 2_000_000,
                probed: true,
                sdrplay_info: None,
                audio_device_id: None,
            });
        }
        let prod = dev.product_name.trim();
        let model = if contains_ci(prod, "mkiii") || contains_ci(prod, "mk3") {
            "RX-888 MkIII"
        } else if contains_ci(prod, "mkii") || contains_ci(prod, "mk2") {
            "RX-888 MkII"
        } else if contains_ci(prod, "rx888") || contains_ci(prod, "rx-888") {
            "RX-888"
        } else if contains_ci(prod, "bbrf103") {
            "BBRF103"
        } else if contains_ci(prod, "hf103") {
            "HF103"
        } else {
            "RX-888 / SDDC Streamer"
        };
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::Rx888Usb,
            vid,
            pid,
            model_name: model.to_string(),
            serial,
            state_badge: "SDDC FX3 Streamer Ready".to_string(),
            supported_rates_hz: Vec::new(),
            recommended_rate_hz: 2_000_000,
            probed: false,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    if sdrplay::matches_vid_pid(vid, pid) {
        let info =
            sdrplay::SdrplayDetectedInfo::from_usb_basic(vid, pid, &serial, &dev.product_name);
        let probed =
            info.fw_state != sdrplay::SdrplayFwState::Unknown && !info.serial.is_empty();
        return Some(from_sdrplay_info(Some(dev.id), info, probed));
    }

    if airspy::matches_vid_pid(vid, pid) {
        let (model, rec) =
            classify_airspy_rates_and_version(&dev.product_name, &serial, "", &[]);
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::AirspyUsb,
            vid,
            pid,
            model_name: model.to_string(),
            serial,
            state_badge: "24 - 1750 MHz USB Bulk Ready".to_string(),
            supported_rates_hz: Vec::new(),
            recommended_rate_hz: rec,
            probed: false,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    if airspyhf::matches_vid_pid(vid, pid) {
        let (model, rec) =
            classify_airspyhf_rates_and_version(&dev.product_name, "", &[]);
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::AirspyHfUsb,
            vid,
            pid,
            model_name: model.to_string(),
            serial,
            state_badge: "HF / VHF High-Dynamic-Range Ready".to_string(),
            supported_rates_hz: Vec::new(),
            recommended_rate_hz: rec,
            probed: false,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    if hackrf::matches_vid_pid(vid, pid) {
        let model = hackrf_board_name(vid, pid, None);
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::HackRfUsb,
            vid,
            pid,
            model_name: model.to_string(),
            serial,
            state_badge: "1 MHz - 6 GHz Wideband USB Ready".to_string(),
            supported_rates_hz: Vec::new(),
            recommended_rate_hz: 8_000_000,
            probed: false,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    if plutosdr::matches_vid_pid(vid, pid) {
        let prod = dev.product_name.trim();
        let model = if !prod.is_empty() && prod != "USB SDR Device" && !contains_ci(prod, "pluto") {
            format!("{prod} (AD936x IIOD)")
        } else {
            "ADALM-Pluto (AD9363 / AD9361)".to_string()
        };
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::PlutoSdrUsb,
            vid,
            pid,
            model_name: model,
            serial,
            state_badge: "IIOD USB Bulk Ready (70 MHz - 6 GHz)".to_string(),
            supported_rates_hz: Vec::new(),
            recommended_rate_hz: 2_400_000,
            probed: true,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    if bladerf::matches_vid_pid(vid, pid) {
        let model = format!("Nuand {}", bladerf::variant_name(vid, pid));
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::BladeRfUsb,
            vid,
            pid,
            model_name: model,
            serial,
            state_badge: "NIOS-II SC16 Q11 USB 3.0 Ready".to_string(),
            supported_rates_hz: Vec::new(),
            recommended_rate_hz: 4_000_000,
            probed: false,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    if limesdr::matches_vid_pid(vid, pid) {
        let badge = match (vid, pid) {
            (0x0403, 0x601f) => "FT601 SuperSpeed FIFO + LMS7002M Ready",
            (0x1d50, 0x6108) => "Cypress FX3 LMS64C + LMS7002M Ready",
            _ => "LMS64C + LMS7002M Stream Ready",
        };
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::LimeSdrUsb,
            vid,
            pid,
            model_name: limesdr::variant_name(vid, pid).to_string(),
            serial,
            state_badge: badge.to_string(),
            supported_rates_hz: Vec::new(),
            recommended_rate_hz: 4_000_000,
            probed: true,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    if funcube::matches_vid_pid(vid, pid) {
        let is_pro_plus = (vid, pid) == (0x04d8, 0xfb31);
        let rate = if is_pro_plus { 192_000 } else { 96_000 };
        return Some(DetectedSdrDevice {
            usb_id: Some(dev.id),
            kind: SourceKind::FuncubeAudioUsb,
            vid,
            pid,
            model_name: funcube::variant_name(vid, pid).to_string(),
            serial,
            state_badge: format!("WebHID + {} kS/s Stereo USB IQ", rate / 1_000),
            supported_rates_hz: vec![rate],
            recommended_rate_hz: rate,
            probed: true,
            sdrplay_info: None,
            audio_device_id: None,
        });
    }

    None
}

pub fn from_sdrplay_info(
    usb_id: Option<u32>,
    info: sdrplay::SdrplayDetectedInfo,
    probed: bool,
) -> DetectedSdrDevice {
    DetectedSdrDevice {
        usb_id,
        kind: SourceKind::SdrplayUsb,
        vid: info.vid,
        pid: info.pid,
        model_name: info.model.display_name().to_string(),
        serial: info.serial.clone(),
        state_badge: info.fw_state.badge().to_string(),
        supported_rates_hz: Vec::new(),
        recommended_rate_hz: 2_000_000,
        probed,
        sdrplay_info: Some(info),
        audio_device_id: None,
    }
}

/// Auto-detects FUNcube Dongle Pro / Pro+ (from WebHID or USB composite handle) and
/// known Stereo USB Audio IQ SDR transceivers/receivers (`FUNcube`, `QDX`, `QMX`, `SoftRock`, `Peaberry`, `RS-HFIQ`).
pub fn detect_funcube_or_audio_iq(
    hid_devices: &[HidDeviceInfo],
    usb_devices: &[UsbDeviceInfo],
    audio_inputs: &[AudioIqInputInfo],
) -> Option<DetectedSdrDevice> {
    // 1. Match known USB Stereo IQ audio inputs first so we can attach `audio_device_id`
    let matched_audio = audio_inputs.iter().find_map(|inp| {
        if inp.id.is_empty() {
            return None;
        }
        classify_audio_iq_label(&inp.label).map(|(model, rate)| (inp, model, rate))
    });

    // 2. Authorized WebHID FUNcube Pro / Pro+
    if let Some(hid) = hid_devices
        .iter()
        .find(|h| funcube::matches_vid_pid(h.vendor_id, h.product_id))
    {
        let is_pro_plus = (hid.vendor_id, hid.product_id) == (0x04d8, 0xfb31);
        let rate = if is_pro_plus { 192_000 } else { 96_000 };
        let audio_id = matched_audio
            .as_ref()
            .map(|(inp, _, _)| inp.id.clone())
            .or_else(|| {
                audio_inputs
                    .iter()
                    .find(|i| contains_ci(&i.label, "funcube") || contains_ci(&i.label, "fcd"))
                    .map(|i| i.id.clone())
            });
        return Some(DetectedSdrDevice {
            usb_id: None,
            kind: SourceKind::FuncubeAudioUsb,
            vid: hid.vendor_id,
            pid: hid.product_id,
            model_name: funcube::variant_name(hid.vendor_id, hid.product_id).to_string(),
            serial: String::new(),
            state_badge: format!("WebHID VFO Ready + {} kS/s Stereo IQ", rate / 1_000),
            supported_rates_hz: vec![rate],
            recommended_rate_hz: rate,
            probed: true,
            sdrplay_info: None,
            audio_device_id: audio_id,
        });
    }

    // 3. Composite USB handle for FUNcube Pro / Pro+ (selected via universal Auto picker)
    if let Some(usb) = usb_devices
        .iter()
        .find(|d| funcube::matches_vid_pid(d.vendor_id, d.product_id))
    {
        let mut det = detect_usb_basic(usb)?;
        det.audio_device_id = matched_audio.map(|(inp, _, _)| inp.id.clone());
        return Some(det);
    }

    // 4. Standalone USB Stereo Audio IQ hardware (QRP Labs QDX/QMX, SoftRock, Peaberry, RS-HFIQ)
    if let Some((inp, model, rate)) = matched_audio {
        return Some(DetectedSdrDevice {
            usb_id: None,
            kind: SourceKind::FuncubeAudioUsb,
            vid: 0,
            pid: 0,
            model_name: model.to_string(),
            serial: String::new(),
            state_badge: format!("USB Stereo Audio IQ ({} kS/s)", rate / 1_000),
            supported_rates_hz: vec![rate],
            recommended_rate_hz: rate,
            probed: true,
            sdrplay_info: None,
            audio_device_id: Some(inp.id.clone()),
        });
    }

    None
}

pub fn classify_audio_iq_label(label: &str) -> Option<(&'static str, u32)> {
    if label.trim().is_empty() {
        return None;
    }
    if contains_ci(label, "funcube") || contains_ci(label, "fcd") {
        if contains_ci(label, "pro+") || contains_ci(label, "v2.0") || contains_ci(label, "plus") {
            Some(("FUNcube Dongle Pro+", 192_000))
        } else {
            Some(("FUNcube Dongle Pro", 96_000))
        }
    } else if contains_ci(label, "qmx") {
        Some(("QRP Labs QMX (Stereo IQ)", 48_000))
    } else if contains_ci(label, "qdx") {
        Some(("QRP Labs QDX (Stereo IQ)", 48_000))
    } else if contains_ci(label, "peaberry") {
        Some(("Peaberry SDR (Stereo IQ)", 96_000))
    } else if contains_ci(label, "rs-hfiq") || contains_ci(label, "rshfiq") {
        Some(("HobbyPCB RS-HFIQ", 96_000))
    } else if contains_ci(label, "softrock") || contains_ci(label, "dg8saq") {
        Some(("SoftRock Ensemble (Stereo IQ)", 96_000))
    } else {
        None
    }
}

/// Applies safe, optimal hardware presets for a newly auto-detected SDR receiver.
pub fn apply_detected_preset(cfg: &mut SourceSettings, det: &DetectedSdrDevice) {
    match det.kind {
        SourceKind::RtlSdrUsb => {
            cfg.sample_rate_hz = 2_400_000;
            cfg.rtl_tuner_agc = true;
            cfg.rtl_direct_sampling = 0;
        }
        SourceKind::Rx888Usb => {
            cfg.sample_rate_hz = det.recommended_rate_hz.max(2_000_000);
            cfg.rx888_randomizer = true;
        }
        SourceKind::SdrplayUsb => {
            if let Some(ref rsp) = det.sdrplay_info {
                cfg.apply_sdrplay_model_preset(rsp.model);
            } else {
                cfg.sample_rate_hz = 2_000_000;
            }
        }
        SourceKind::AirspyUsb => {
            if !det.supported_rates_hz.is_empty() {
                if !det.supported_rates_hz.contains(&cfg.sample_rate_hz) {
                    cfg.sample_rate_hz = det.recommended_rate_hz;
                }
            } else {
                cfg.sample_rate_hz = det.recommended_rate_hz;
            }
        }
        SourceKind::AirspyHfUsb => {
            if !det.supported_rates_hz.is_empty() {
                if !det.supported_rates_hz.contains(&cfg.sample_rate_hz) {
                    cfg.sample_rate_hz = det.recommended_rate_hz;
                }
            } else {
                cfg.sample_rate_hz = det.recommended_rate_hz;
            }
            cfg.airspyhf_agc = true;
        }
        SourceKind::HackRfUsb => {
            cfg.sample_rate_hz = if super::js_bridge::js_is_android() {
                4_000_000
            } else {
                8_000_000
            };
            cfg.hackrf_lna_db = 24;
            cfg.hackrf_vga_db = 28;
        }
        SourceKind::PlutoSdrUsb => {
            cfg.sample_rate_hz = 2_400_000;
            cfg.pluto_agc = true;
        }
        SourceKind::BladeRfUsb => {
            cfg.sample_rate_hz = 4_000_000;
            cfg.bladerf_agc = true;
        }
        SourceKind::LimeSdrUsb => {
            cfg.sample_rate_hz = 4_000_000;
            cfg.limesdr_lna_path = 0;
            cfg.limesdr_12bit_compressed = true;
        }
        SourceKind::FuncubeAudioUsb => {
            cfg.sample_rate_hz = det.recommended_rate_hz;
            if let Some(ref audio_id) = det.audio_device_id {
                if !audio_id.is_empty() {
                    cfg.funcube_device_id = audio_id.clone();
                }
            }
        }
        _ => {}
    }
}

/// Passively probes a connected USB SDR using **strictly read-only EP0 IN requests**
/// (never resets, never modifies mode/GPIO/clocks, never interferes with active streams,
/// and always closes the USB interface immediately).
#[cfg(target_arch = "wasm32")]
pub async fn probe_usb_device_passive(dev: &UsbDeviceInfo) -> Option<DetectedSdrDevice> {
    use super::js_bridge;
    use super::webusb::io;

    let mut base = detect_usb_basic(dev)?;
    if base.probed {
        return Some(base);
    }

    if !js_bridge::js_webusb_begin_probe(dev.id) {
        return Some(base);
    }

    let probed_res: Option<DetectedSdrDevice> = async {
        match base.kind {
            SourceKind::SdrplayUsb => {
                let info = sdrplay::driver::SdrplayUsb::probe_connected_board(dev).await;
                return Some(from_sdrplay_info(Some(dev.id), info, true));
            }

            SourceKind::AirspyUsb => {
                if io::open_and_claim(dev.id, 1, 0, -1).await.is_ok() {
                    let mut fw_ver = String::new();
                    if let Ok(bytes) = io::vendor_in(dev.id, 10, 0, 0, 128).await {
                        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                        fw_ver = String::from_utf8_lossy(&bytes[..end]).trim().to_string();
                    }
                    let mut rates = Vec::new();
                    if let Ok(cnt_b) = io::vendor_in(dev.id, 25, 0, 0, 4).await {
                        if cnt_b.len() >= 4 {
                            let cnt = u32::from_le_bytes([cnt_b[0], cnt_b[1], cnt_b[2], cnt_b[3]]);
                            if (1..=16).contains(&cnt) {
                                if let Ok(buf) =
                                    io::vendor_in(dev.id, 25, 0, cnt as u16, (cnt * 4) as u16).await
                                {
                                    for c in buf.chunks_exact(4) {
                                        let r = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                                        if (200_000..=40_000_000).contains(&r) && !rates.contains(&r)
                                        {
                                            rates.push(r);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    rates.sort_unstable();
                    let (model, rec) = classify_airspy_rates_and_version(
                        &dev.product_name,
                        &dev.serial_number,
                        &fw_ver,
                        &rates,
                    );
                    base.model_name = model.to_string();
                    base.recommended_rate_hz = rec;
                    if !rates.is_empty() {
                        let rate_summary: Vec<String> = rates
                            .iter()
                            .map(|&r| DetectedSdrDevice::format_rate_label(r))
                            .collect();
                        base.state_badge = if fw_ver.is_empty() {
                            format!("Rates: {}", rate_summary.join(", "))
                        } else {
                            format!("{fw_ver} ({})", rate_summary.join(" / "))
                        };
                        base.supported_rates_hz = rates;
                    } else if !fw_ver.is_empty() {
                        base.state_badge = fw_ver;
                    }
                }
                base.probed = true;
            }

            SourceKind::AirspyHfUsb => {
                if io::open_and_claim(dev.id, 1, 0, -1).await.is_ok() {
                    let mut fw_ver = String::new();
                    if let Ok(bytes) = io::vendor_in(dev.id, 9, 0, 0, 64).await {
                        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                        fw_ver = String::from_utf8_lossy(&bytes[..end]).trim().to_string();
                    }
                    let mut rates = Vec::new();
                    if let Ok(cnt_b) = io::vendor_in(dev.id, 3, 0, 0, 4).await {
                        if cnt_b.len() == 4 {
                            let cnt =
                                u32::from_le_bytes([cnt_b[0], cnt_b[1], cnt_b[2], cnt_b[3]]).min(16);
                            if cnt > 0 {
                                if let Ok(buf) =
                                    io::vendor_in(dev.id, 3, 0, cnt as u16, (cnt * 4) as u16).await
                                {
                                    for c in buf.chunks_exact(4) {
                                        let r = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                                        if (48_000..=5_000_000).contains(&r) && !rates.contains(&r) {
                                            rates.push(r);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let (model, rec) =
                        classify_airspyhf_rates_and_version(&dev.product_name, &fw_ver, &rates);
                    base.model_name = model.to_string();
                    base.recommended_rate_hz = rec;
                    if let Some(&max_r) = rates.iter().max() {
                        base.state_badge = if fw_ver.is_empty() {
                            format!("Up to {}", DetectedSdrDevice::format_rate_label(max_r))
                        } else {
                            format!(
                                "{fw_ver} (up to {})",
                                DetectedSdrDevice::format_rate_label(max_r)
                            )
                        };
                    } else if !fw_ver.is_empty() {
                        base.state_badge = fw_ver;
                    }
                    base.supported_rates_hz = rates;
                }
                base.probed = true;
            }

            SourceKind::Rx888Usb => {
                if !rx888::is_fx3_bootloader(dev.vendor_id, dev.product_id)
                    && io::open_and_claim(dev.id, 1, 0, -1).await.is_ok()
                {
                    // Pure 4-byte read-only `CMD_TESTFX3 (0xAC)` query
                    if let Ok(info) = io::vendor_in(dev.id, 0xAC, 0, 0, 4).await {
                        if info.len() >= 3 {
                            let model = rx888::SddcRadioModel::from_code(info[0]);
                            base.model_name = model.name().to_string();
                            base.state_badge = format!("SDDC FW v{}.{}", info[1], info[2]);
                        }
                    }
                }
                base.probed = true;
            }

            SourceKind::HackRfUsb => {
                if io::open_and_claim(dev.id, 1, 0, -1).await.is_ok() {
                    let board_id = io::vendor_in(dev.id, 14, 0, 0, 1)
                        .await
                        .ok()
                        .and_then(|b| b.first().copied());
                    let mut fw_ver = String::new();
                    if let Ok(ver_b) = io::vendor_in(dev.id, 15, 0, 0, 64).await {
                        let end = ver_b.iter().position(|&b| b == 0).unwrap_or(ver_b.len());
                        fw_ver = String::from_utf8_lossy(&ver_b[..end]).trim().to_string();
                    }

                    base.model_name =
                        hackrf_board_name(dev.vendor_id, dev.product_id, board_id).to_string();
                    if !fw_ver.is_empty() {
                        base.state_badge = format!("FW {fw_ver}");
                    }
                }
                base.probed = true;
            }

            SourceKind::BladeRfUsb => {
                if io::open_and_claim(dev.id, 1, 0, -1).await.is_ok() {
                    let fx3_ver = io::vendor_in(dev.id, 0, 0, 0, 4).await.ok().and_then(|b| {
                        if b.len() >= 4 {
                            let maj = u16::from_le_bytes([b[0], b[1]]);
                            let min = u16::from_le_bytes([b[2], b[3]]);
                            Some(format!("FX3 v{maj}.{min}"))
                        } else {
                            None
                        }
                    });
                    let fpga_loaded = io::vendor_in(dev.id, 1, 0, 0, 4)
                        .await
                        .ok()
                        .and_then(|b| b.first().map(|&v| v != 0));

                    match (fx3_ver, fpga_loaded) {
                        (Some(ver), Some(loaded)) => {
                            base.state_badge = format!(
                                "{ver} - {}",
                                if loaded {
                                    "FPGA Loaded"
                                } else {
                                    "FPGA Unconfigured"
                                }
                            );
                        }
                        (Some(ver), None) => base.state_badge = ver,
                        _ => {}
                    }
                }
                base.probed = true;
            }

            _ => {
                base.probed = true;
            }
        }

        Some(base)
    }
    .await;

    let _ = js_bridge::js_webusb_end_probe(dev.id).await;
    probed_res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb(
        id: u32,
        vid: u16,
        pid: u16,
        mfg: &str,
        prod: &str,
        sn: &str,
    ) -> UsbDeviceInfo {
        UsbDeviceInfo {
            id,
            vendor_id: vid,
            product_id: pid,
            manufacturer_name: mfg.to_string(),
            product_name: prod.to_string(),
            serial_number: sn.to_string(),
        }
    }

    #[test]
    fn autodetects_all_sdr_families_and_applies_hardware_presets() {
        // 1. RTL-SDR Blog V4 vs V3
        let rtl_v4 = detect_usb_basic(&usb(1, 0x0bda, 0x2838, "RTLSDRBlog", "Blog V4", "00000001"))
            .expect("RTL-SDR Blog V4");
        assert_eq!(rtl_v4.kind, SourceKind::RtlSdrUsb);
        assert_eq!(rtl_v4.model_name, "RTL-SDR Blog V4");

        let rtl_v3 = detect_usb_basic(&usb(
            2,
            0x0bda,
            0x2838,
            "RTLSDRBlog",
            "RTL2838UHIDIR",
            "00000001",
        ))
        .expect("RTL-SDR Blog V3");
        assert_eq!(rtl_v3.model_name, "RTL-SDR Blog V3");

        // 2. RX-888 cold-boot FX3 vs active MkII
        let fx3 = detect_usb_basic(&usb(3, 0x04b4, 0x00f3, "Cypress", "FX3", ""))
            .expect("FX3 bootloader");
        assert_eq!(fx3.kind, SourceKind::Rx888Usb);
        assert!(fx3.probed);
        assert!(fx3.state_badge.contains("SDDC_FX3.img"));

        let rx888 = detect_usb_basic(&usb(4, 0x04b4, 0x00f1, "SDDC", "RX888 MkII", ""))
            .expect("RX-888 MkII");
        assert_eq!(rx888.kind, SourceKind::Rx888Usb);
        assert_eq!(rx888.model_name, "RX-888 MkII");

        // 3. Airspy Mini vs Airspy R2 (sharing 1d50:60a1!)
        let (mini_name, mini_rate) = classify_airspy_rates_and_version(
            "AIRSPY",
            "AIRSPY SN:C3D067DC261E9D1F",
            "Airspy MINI v1.0.0-rc10-6",
            &[3_000_000, 6_000_000],
        );
        assert_eq!(mini_name, "Airspy Mini");
        assert_eq!(mini_rate, 3_000_000);

        let (r2_name, r2_rate) = classify_airspy_rates_and_version(
            "AIRSPY",
            "AIRSPY SN:1234",
            "Airspy NOS v1.0.0-rc10-6",
            &[2_500_000, 10_000_000],
        );
        assert_eq!(r2_name, "Airspy R2");
        assert_eq!(r2_rate, 2_500_000);

        let mut cfg = SourceSettings::default();
        cfg.sample_rate_hz = 3_000_000;
        let mut det_r2 = detect_usb_basic(&usb(5, 0x1d50, 0x60a1, "AIRSPY", "AIRSPY", "")).unwrap();
        det_r2.model_name = r2_name.to_string();
        det_r2.supported_rates_hz = vec![2_500_000, 10_000_000];
        det_r2.recommended_rate_hz = r2_rate;
        apply_detected_preset(&mut cfg, &det_r2);
        assert_eq!(cfg.sample_rate_hz, 2_500_000);

        // 4. Airspy HF+ vs Airspy HF+ Discovery (sharing 03eb:800c!)
        let (disc_name, _) =
            classify_airspyhf_rates_and_version("Airspy HF+", "R3.0.7-CD", &[912_000, 768_000]);
        assert_eq!(disc_name, "Airspy HF+ Discovery");
        let (hf_name, _) =
            classify_airspyhf_rates_and_version("Airspy HF+", "R1.6.8", &[768_000, 384_000]);
        assert_eq!(hf_name, "Airspy HF+ / Dual Port");

        // 5. HackRF, ADALM-Pluto, Nuand bladeRF 2.0, LimeSDR-Mini
        let hack = detect_usb_basic(&usb(6, 0x1d50, 0x6089, "Great Scott", "HackRF One", ""))
            .expect("HackRF");
        assert_eq!(hack.kind, SourceKind::HackRfUsb);
        assert_eq!(hackrf_board_name(0x1d50, 0x6089, Some(4)), "HackRF One (r9)");

        let pluto = detect_usb_basic(&usb(7, 0x0456, 0xb673, "Analog Devices", "PlutoSDR", ""))
            .expect("PlutoSDR");
        assert_eq!(pluto.kind, SourceKind::PlutoSdrUsb);

        let blade2 = detect_usb_basic(&usb(8, 0x2cf0, 0x5250, "Nuand", "bladeRF 2.0", ""))
            .expect("bladeRF 2.0");
        assert_eq!(blade2.kind, SourceKind::BladeRfUsb);
        assert!(blade2.model_name.contains("2.0 micro"));

        let lime_mini = detect_usb_basic(&usb(9, 0x0403, 0x601f, "FTDI", "LimeSDR Mini", ""))
            .expect("LimeSDR-Mini");
        assert_eq!(lime_mini.kind, SourceKind::LimeSdrUsb);
        assert!(lime_mini.model_name.contains("LimeSDR-Mini"));

        // 6. FUNcube Dongle Pro+ & QRP Labs QMX USB Stereo Audio IQ
        let fcd_det = detect_funcube_or_audio_iq(
            &[HidDeviceInfo {
                vendor_id: 0x04d8,
                product_id: 0xfb31,
                product_name: "FUNcube Dongle V2.0".to_string(),
            }],
            &[],
            &[AudioIqInputInfo {
                id: "alsa-fcd-plus".to_string(),
                label: "FUNcube Dongle V2.0 Analog Stereo".to_string(),
            }],
        )
        .expect("FUNcube Pro+");
        assert_eq!(fcd_det.kind, SourceKind::FuncubeAudioUsb);
        assert_eq!(fcd_det.recommended_rate_hz, 192_000);
        assert_eq!(fcd_det.audio_device_id.as_deref(), Some("alsa-fcd-plus"));
        apply_detected_preset(&mut cfg, &fcd_det);
        assert_eq!(cfg.sample_rate_hz, 192_000);
        assert_eq!(cfg.funcube_device_id, "alsa-fcd-plus");

        let qmx_det = detect_funcube_or_audio_iq(
            &[],
            &[],
            &[AudioIqInputInfo {
                id: "usb-qrp-labs-qmx".to_string(),
                label: "QRP Labs QMX Transceiver Stereo".to_string(),
            }],
        )
        .expect("QMX");
        assert_eq!(qmx_det.model_name, "QRP Labs QMX (Stereo IQ)");
        assert_eq!(qmx_det.recommended_rate_hz, 48_000);
    }
}
