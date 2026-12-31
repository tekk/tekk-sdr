pub mod autodetect;
pub mod js_bridge;
pub mod network;
pub mod webusb;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

use autodetect::{DetectedSdrDevice, HidDeviceInfo};
use network::{AddressSpaceKind, LocalNetworkPermState, WsIqFormat};
use webusb::UsbDeviceInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SourceKind {
    #[default]
    RtlSdrUsb,
    Rx888Usb,
    SdrplayUsb,
    AirspyUsb,
    AirspyHfUsb,
    HackRfUsb,
    PlutoSdrUsb,
    BladeRfUsb,
    LimeSdrUsb,
    FuncubeAudioUsb,
    WebSocketIq,
    #[serde(other)]
    LegacyRemoved,
}

impl SourceKind {
    pub const ALL: [SourceKind; 11] = [
        SourceKind::RtlSdrUsb,
        SourceKind::Rx888Usb,
        SourceKind::SdrplayUsb,
        SourceKind::AirspyUsb,
        SourceKind::AirspyHfUsb,
        SourceKind::HackRfUsb,
        SourceKind::PlutoSdrUsb,
        SourceKind::BladeRfUsb,
        SourceKind::LimeSdrUsb,
        SourceKind::FuncubeAudioUsb,
        SourceKind::WebSocketIq,
    ];

    pub fn sanitize(self) -> Self {
        match self {
            SourceKind::LegacyRemoved => SourceKind::RtlSdrUsb,
            other => other,
        }
    }

    pub fn default_sample_rate_hz(self) -> u32 {
        match self.sanitize() {
            SourceKind::RtlSdrUsb | SourceKind::PlutoSdrUsb => 2_400_000,
            SourceKind::Rx888Usb | SourceKind::SdrplayUsb | SourceKind::WebSocketIq => 2_000_000,
            SourceKind::AirspyUsb => 3_000_000,
            SourceKind::AirspyHfUsb => 768_000,
            SourceKind::HackRfUsb => {
                if js_bridge::js_is_android() {
                    4_000_000
                } else {
                    8_000_000
                }
            }
            SourceKind::BladeRfUsb | SourceKind::LimeSdrUsb => 4_000_000,
            SourceKind::FuncubeAudioUsb => 192_000,
            SourceKind::LegacyRemoved => 2_400_000,
        }
    }

    pub fn label(self) -> &'static str {
        match self.sanitize() {
            SourceKind::RtlSdrUsb => "RTL-SDR",
            SourceKind::Rx888Usb => "RX-888 / MkII / SDDC",
            SourceKind::SdrplayUsb => "SDRplay RSP / Mirics",
            SourceKind::AirspyUsb => "Airspy R2 / Mini",
            SourceKind::AirspyHfUsb => "Airspy HF+ / Discovery",
            SourceKind::HackRfUsb => "HackRF One",
            SourceKind::PlutoSdrUsb => "ADALM-Pluto",
            SourceKind::BladeRfUsb => "Nuand bladeRF 1.0 / 2.0",
            SourceKind::LimeSdrUsb => "LimeSDR USB / Mini",
            SourceKind::FuncubeAudioUsb => "FUNcube / USB Audio IQ (WebHID)",
            SourceKind::WebSocketIq => "WebSocket IQ (ws:// / wss://)",
            SourceKind::LegacyRemoved => "RTL-SDR",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self.sanitize() {
            SourceKind::RtlSdrUsb => "USB: RTL-SDR",
            SourceKind::Rx888Usb => "USB: RX-888",
            SourceKind::SdrplayUsb => "USB: SDRplay",
            SourceKind::AirspyUsb => "USB: Airspy",
            SourceKind::AirspyHfUsb => "USB: Airspy HF+",
            SourceKind::HackRfUsb => "USB: HackRF",
            SourceKind::PlutoSdrUsb => "USB: PlutoSDR",
            SourceKind::BladeRfUsb => "USB: bladeRF",
            SourceKind::LimeSdrUsb => "USB: LimeSDR",
            SourceKind::FuncubeAudioUsb => "USB: Audio IQ",
            SourceKind::WebSocketIq => "NET: WebSocket",
            SourceKind::LegacyRemoved => "USB: RTL-SDR",
        }
    }

    pub fn is_webusb(self) -> bool {
        matches!(
            self.sanitize(),
            SourceKind::RtlSdrUsb
                | SourceKind::Rx888Usb
                | SourceKind::SdrplayUsb
                | SourceKind::AirspyUsb
                | SourceKind::AirspyHfUsb
                | SourceKind::HackRfUsb
                | SourceKind::PlutoSdrUsb
                | SourceKind::BladeRfUsb
                | SourceKind::LimeSdrUsb
        )
    }

    pub fn is_funcube_audio(self) -> bool {
        self.sanitize() == SourceKind::FuncubeAudioUsb
    }

    pub fn usb_filters_json(self) -> &'static str {
        match self.sanitize() {
            SourceKind::RtlSdrUsb => webusb::rtlsdr::FILTERS_JSON,
            SourceKind::Rx888Usb => webusb::rx888::FILTERS_JSON,
            SourceKind::SdrplayUsb => webusb::sdrplay::FILTERS_JSON,
            SourceKind::AirspyUsb => webusb::airspy::FILTERS_JSON,
            SourceKind::AirspyHfUsb => webusb::airspyhf::FILTERS_JSON,
            SourceKind::HackRfUsb => webusb::hackrf::FILTERS_JSON,
            SourceKind::PlutoSdrUsb => webusb::plutosdr::FILTERS_JSON,
            SourceKind::BladeRfUsb => webusb::bladerf::FILTERS_JSON,
            SourceKind::LimeSdrUsb => webusb::limesdr::FILTERS_JSON,
            SourceKind::FuncubeAudioUsb => webusb::funcube::FILTERS_JSON,
            _ => "[]",
        }
    }

    pub fn matches_usb_device(self, dev: &UsbDeviceInfo) -> bool {
        match self.sanitize() {
            SourceKind::RtlSdrUsb => webusb::rtlsdr::matches_vid_pid(dev.vendor_id, dev.product_id),
            SourceKind::Rx888Usb => webusb::rx888::matches_vid_pid(dev.vendor_id, dev.product_id),
            SourceKind::SdrplayUsb => {
                webusb::sdrplay::matches_vid_pid(dev.vendor_id, dev.product_id)
            }
            SourceKind::AirspyUsb => webusb::airspy::matches_vid_pid(dev.vendor_id, dev.product_id),
            SourceKind::AirspyHfUsb => {
                webusb::airspyhf::matches_vid_pid(dev.vendor_id, dev.product_id)
            }
            SourceKind::HackRfUsb => webusb::hackrf::matches_vid_pid(dev.vendor_id, dev.product_id),
            SourceKind::PlutoSdrUsb => {
                webusb::plutosdr::matches_vid_pid(dev.vendor_id, dev.product_id)
            }
            SourceKind::BladeRfUsb => {
                webusb::bladerf::matches_vid_pid(dev.vendor_id, dev.product_id)
            }
            SourceKind::LimeSdrUsb => {
                webusb::limesdr::matches_vid_pid(dev.vendor_id, dev.product_id)
            }
            SourceKind::FuncubeAudioUsb => {
                webusb::funcube::matches_vid_pid(dev.vendor_id, dev.product_id)
            }
            _ => false,
        }
    }

    pub fn detect_from_usb(dev: &UsbDeviceInfo) -> Option<SourceKind> {
        for kind in Self::ALL {
            if (kind.is_webusb() || kind.is_funcube_audio()) && kind.matches_usb_device(dev) {
                return Some(kind);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioIqInputInfo {
    pub id: String,
    pub label: String,
}

fn default_ws_url() -> String {
    network::DEFAULT_WS_IQ_URL.to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceSettings {
    pub kind: SourceKind,
    pub sample_rate_hz: u32,
    pub ppm_correction: i32,
    pub iq_invert: bool,
    pub bias_tee: bool,

    // RTL-SDR (WebUSB)
    pub rtl_tuner_agc: bool,
    pub rtl_digital_agc: bool,
    pub rtl_gain_tenths_db: i32,
    pub rtl_direct_sampling: u8,
    pub rtl_offset_tuning: bool,

    // HackRF One (WebUSB)
    pub hackrf_lna_db: u8,
    pub hackrf_vga_db: u8,
    pub hackrf_amp_enable: bool,

    // Airspy R2 / Mini (WebUSB)
    pub airspy_lna_agc: bool,
    pub airspy_mixer_agc: bool,
    pub airspy_lna_gain: u8,
    pub airspy_mixer_gain: u8,
    pub airspy_vga_gain: u8,

    // ADALM-Pluto (WebUSB)
    pub pluto_agc: bool,
    pub pluto_gain_db: i32,

    // RX-888 / MkII / MkIII / SDDC (WebUSB)
    pub rx888_hf_att_db: f32,
    pub rx888_if_gain_idx: u8,
    pub rx888_vhf_lna_idx: u8,
    pub rx888_dither: bool,
    pub rx888_randomizer: bool,
    pub rx888_pga: bool,

    // SDRplay RSP / Mirics MSi2500 (WebUSB)
    pub sdrplay_gain_db: i32,
    pub sdrplay_lna_enable: bool,
    pub sdrplay_antenna_port: u8,
    pub sdrplay_fm_dab_notch: bool,
    pub sdrplay_prefer_isoc: bool,

    // Airspy HF+ / Discovery (WebUSB)
    pub airspyhf_agc: bool,
    pub airspyhf_agc_high: bool,
    pub airspyhf_preamp: bool,
    pub airspyhf_att_db: u8,

    // Nuand bladeRF 1.0 / 2.0 micro (WebUSB)
    pub bladerf_agc: bool,
    pub bladerf_gain_db: i32,

    // LimeSDR USB / Mini (WebUSB)
    pub limesdr_gain_db: u8,
    pub limesdr_lna_path: u8,
    pub limesdr_12bit_compressed: bool,

    // FUNcube Dongle Pro / Pro+ & Stereo USB Audio IQ (WebHID + WebAudio)
    pub funcube_device_id: String,
    pub funcube_lna_enable: bool,
    pub funcube_mixer_enable: bool,
    pub funcube_if_gain_db: u8,
    pub funcube_swap_iq: bool,
    pub funcube_software_gain_db: f32,

    // Browser-native WebSocket IQ (ws:// via Local Network Access, or wss://)
    #[serde(default = "default_ws_url")]
    pub ws_url: String,
    pub ws_format: WsIqFormat,
    #[serde(default = "default_true")]
    pub ws_json_control: bool,
}

impl SourceSettings {
    pub fn sanitize(&mut self) {
        self.kind = self.kind.sanitize();
        if self.ws_url.trim().is_empty() {
            self.ws_url = default_ws_url();
        }
    }

    pub fn active_network_target(&self) -> (&str, u16) {
        let url = self.ws_url.trim();
        let port = network::extract_port_or_default(url, 80);
        (url, port)
    }

    pub fn target_address_space(&self) -> AddressSpaceKind {
        network::classify_host_space(&self.ws_url)
    }

    pub fn sanitize_for_sdrplay_model(&mut self, model: webusb::sdrplay::SdrplayModel) {
        model.sanitize_settings(
            &mut self.sdrplay_antenna_port,
            &mut self.sdrplay_fm_dab_notch,
            &mut self.bias_tee,
        );
    }

    pub fn apply_sdrplay_model_preset(&mut self, model: webusb::sdrplay::SdrplayModel) {
        model.apply_preset(
            &mut self.sample_rate_hz,
            &mut self.sdrplay_gain_db,
            &mut self.sdrplay_lna_enable,
            &mut self.sdrplay_antenna_port,
            &mut self.sdrplay_fm_dab_notch,
            &mut self.bias_tee,
        );
    }
}

impl Default for SourceSettings {
    fn default() -> Self {
        Self {
            kind: SourceKind::RtlSdrUsb,
            sample_rate_hz: 2_400_000,
            ppm_correction: 0,
            iq_invert: false,
            bias_tee: false,

            rtl_tuner_agc: true,
            rtl_digital_agc: false,
            rtl_gain_tenths_db: 280,
            rtl_direct_sampling: 0,
            rtl_offset_tuning: false,

            hackrf_lna_db: 24,
            hackrf_vga_db: 28,
            hackrf_amp_enable: false,

            airspy_lna_agc: false,
            airspy_mixer_agc: false,
            airspy_lna_gain: 10,
            airspy_mixer_gain: 10,
            airspy_vga_gain: 10,

            pluto_agc: true,
            pluto_gain_db: 40,

            rx888_hf_att_db: 10.0,
            rx888_if_gain_idx: 24,
            rx888_vhf_lna_idx: 14,
            rx888_dither: false,
            rx888_randomizer: true,
            rx888_pga: false,

            sdrplay_gain_db: 48,
            sdrplay_lna_enable: true,
            sdrplay_antenna_port: 0,
            sdrplay_fm_dab_notch: false,
            sdrplay_prefer_isoc: false,

            airspyhf_agc: true,
            airspyhf_agc_high: false,
            airspyhf_preamp: false,
            airspyhf_att_db: 0,

            bladerf_agc: true,
            bladerf_gain_db: 36,

            limesdr_gain_db: 44,
            limesdr_lna_path: 0,
            limesdr_12bit_compressed: true,

            funcube_device_id: String::new(),
            funcube_lna_enable: true,
            funcube_mixer_enable: true,
            funcube_if_gain_db: 12,
            funcube_swap_iq: false,
            funcube_software_gain_db: 0.0,

            ws_url: default_ws_url(),
            ws_format: WsIqFormat::Cs16Le,
            ws_json_control: true,
        }
    }
}

#[derive(Debug, Clone)]
pub enum LiveCommand {
    SetCenterFreq(u64),
    UpdateGains(SourceSettings),
}

pub struct SharedHardwareState {
    pub running: bool,
    pub connecting: bool,
    pub active_transport_label: String,
    pub status_message: String,
    pub last_error: Option<String>,
    pub paired_usb_devices: Vec<UsbDeviceInfo>,
    pub selected_usb_id: Option<u32>,
    pub detected_devices: Vec<DetectedSdrDevice>,
    pub paired_hid_devices: Vec<HidDeviceInfo>,
    pub applied_preset_keys: Vec<String>,
    pub pending_detected_preset: Option<DetectedSdrDevice>,
    pub detected_sdrplay: Option<webusb::sdrplay::SdrplayDetectedInfo>,
    pub last_sdrplay_preset_key: String,
    pub pending_autodetect_kind: Option<SourceKind>,
    pub pending_sdrplay_preset: Option<webusb::sdrplay::SdrplayModel>,
    pub audio_iq_inputs: Vec<AudioIqInputInfo>,
    pub funcube_hid_label: Option<String>,
    pub local_network_perm: LocalNetworkPermState,
    pub loopback_network_perm: LocalNetworkPermState,
    pub origin_is_public: bool,
    pub lna_requesting: bool,
    pub effective_sample_rate_hz: u32,
    pub iq_chunks: VecDeque<Vec<Complex32>>,
    pub live_commands: VecDeque<LiveCommand>,
    pub stop_flag: bool,
    pub bytes_per_sec: f64,
    pub accum_bytes: usize,
}

impl Default for SharedHardwareState {
    fn default() -> Self {
        Self {
            running: false,
            connecting: false,
            active_transport_label: "Idle".to_string(),
            status_message: "Ready".to_string(),
            last_error: None,
            paired_usb_devices: Vec::new(),
            selected_usb_id: None,
            detected_devices: Vec::new(),
            paired_hid_devices: Vec::new(),
            applied_preset_keys: Vec::new(),
            pending_detected_preset: None,
            detected_sdrplay: None,
            last_sdrplay_preset_key: String::new(),
            pending_autodetect_kind: None,
            pending_sdrplay_preset: None,
            audio_iq_inputs: Vec::new(),
            funcube_hid_label: None,
            local_network_perm: LocalNetworkPermState::Unknown,
            loopback_network_perm: LocalNetworkPermState::Unknown,
            origin_is_public: false,
            lna_requesting: false,
            effective_sample_rate_hz: 2_400_000,
            iq_chunks: VecDeque::with_capacity(32),
            live_commands: VecDeque::new(),
            stop_flag: false,
            bytes_per_sec: 0.0,
            accum_bytes: 0,
        }
    }
}

impl SharedHardwareState {
    pub fn perm_for_space(&self, space: AddressSpaceKind) -> LocalNetworkPermState {
        match space {
            AddressSpaceKind::Public => LocalNetworkPermState::NotRequired,
            AddressSpaceKind::Loopback => self.loopback_network_perm,
            AddressSpaceKind::Local => self.local_network_perm,
        }
    }

    pub fn apply_lna_snapshot(&mut self, snap: &network::LnaPermissionSnapshot) {
        self.origin_is_public = snap.origin_space == "public";
        self.local_network_perm = LocalNetworkPermState::from_js_str(&snap.local_network);
        self.loopback_network_perm = LocalNetworkPermState::from_js_str(&snap.loopback_network);
    }

    pub fn push_iq(&mut self, chunk: Vec<Complex32>, raw_bytes: usize) {
        if chunk.is_empty() {
            return;
        }
        self.accum_bytes = self.accum_bytes.saturating_add(raw_bytes);
        if self.iq_chunks.len() >= 128 {
            self.iq_chunks.pop_front();
        }
        self.iq_chunks.push_back(chunk);
    }

    pub fn record_sdrplay_detection(&mut self, info: webusb::sdrplay::SdrplayDetectedInfo) {
        let key = info.preset_key();
        if self.last_sdrplay_preset_key != key {
            self.last_sdrplay_preset_key = key;
            self.pending_sdrplay_preset = Some(info.model);
        }
        self.detected_sdrplay = Some(info);
    }

    pub fn record_detected_device(&mut self, det: DetectedSdrDevice) {
        if let Some(ref rsp) = det.sdrplay_info {
            self.record_sdrplay_detection(rsp.clone());
        }
        let key = det.preset_key();
        if !self.applied_preset_keys.contains(&key) {
            self.applied_preset_keys.push(key);
            self.pending_detected_preset = Some(det.clone());
        }
        if let Some(uid) = det.usb_id {
            if let Some(slot) = self.detected_devices.iter_mut().find(|d| d.usb_id == Some(uid)) {
                *slot = det;
                return;
            }
        } else if let Some(slot) = self
            .detected_devices
            .iter_mut()
            .find(|d| d.usb_id.is_none() && d.kind == det.kind)
        {
            *slot = det;
            return;
        }
        self.detected_devices.push(det);
    }

    pub fn detected_for_kind(&self, kind: SourceKind) -> Option<&DetectedSdrDevice> {
        if let Some(sel_id) = self.selected_usb_id {
            if let Some(found) = self
                .detected_devices
                .iter()
                .find(|d| d.usb_id == Some(sel_id) && d.kind == kind)
            {
                return Some(found);
            }
        }
        self.detected_devices.iter().find(|d| d.kind == kind)
    }

    pub fn refresh_funcube_audio_detection(&mut self) {
        if let Some(det) = autodetect::detect_funcube_or_audio_iq(
            &self.paired_hid_devices,
            &self.paired_usb_devices,
            &self.audio_iq_inputs,
        ) {
            self.record_detected_device(det);
        } else {
            self.detected_devices
                .retain(|d| !(d.usb_id.is_none() && d.kind == SourceKind::FuncubeAudioUsb));
        }
    }
}

#[derive(Clone, Default)]
pub struct HardwareController {
    pub shared: Rc<RefCell<SharedHardwareState>>,
}

impl HardwareController {
    pub fn new() -> Self {
        let ctrl = Self {
            shared: Rc::new(RefCell::new(SharedHardwareState::default())),
        };
        ctrl.refresh_paired_usb();
        ctrl.refresh_paired_hid();
        ctrl.refresh_audio_iq_inputs();
        ctrl.refresh_lna_permissions();
        ctrl
    }

    pub fn is_running(&self) -> bool {
        let st = self.shared.borrow();
        st.running || st.connecting
    }

    pub fn on_source_kind_changed(&self, new_kind: SourceKind) {
        let mut st = self.shared.borrow_mut();
        if !st.running && !st.connecting {
            st.last_error = None;
            st.status_message = "Ready".to_string();
            if let Some(found) = st
                .paired_usb_devices
                .iter()
                .find(|d| new_kind.matches_usb_device(d))
            {
                st.selected_usb_id = Some(found.id);
            }
        }
    }

    pub fn refresh_lna_permissions(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let shared = self.shared.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(val) = js_bridge::js_lna_query_permissions().await {
                    if let Some(json) = val.as_string() {
                        if let Ok(snap) =
                            serde_json::from_str::<network::LnaPermissionSnapshot>(&json)
                        {
                            shared.borrow_mut().apply_lna_snapshot(&snap);
                        }
                    }
                }
            });
        }
    }

    pub fn request_local_network_access(&self, settings: &SourceSettings, ctx: egui::Context) {
        #[cfg(target_arch = "wasm32")]
        {
            let (raw_url, port_hint) = settings.active_network_target();
            let target_url = raw_url.trim().to_string();
            let target_space = settings.target_address_space();
            let shared = self.shared.clone();
            {
                let mut st = shared.borrow_mut();
                if st.lna_requesting {
                    return;
                }
                st.lna_requesting = true;
                st.last_error = None;
                st.status_message = "Allow Local Network Access in Chrome popup...".to_string();
            }
            ctx.request_repaint();

            wasm_bindgen_futures::spawn_local(async move {
                match js_bridge::js_lna_request_access(&target_url, port_hint).await {
                    Ok(val) => {
                        let mut st = shared.borrow_mut();
                        st.lna_requesting = false;
                        if let Some(json) = val.as_string() {
                            if let Ok(snap) =
                                serde_json::from_str::<network::LnaPermissionSnapshot>(&json)
                            {
                                st.apply_lna_snapshot(&snap);
                            }
                        }
                        st.last_error = None;
                        st.status_message = match st.perm_for_space(target_space) {
                            LocalNetworkPermState::Granted | LocalNetworkPermState::NotRequired => {
                                "Local network access granted".to_string()
                            }
                            _ => "Local network ready".to_string(),
                        };
                    }
                    Err(e) => {
                        let err_msg = js_bridge::format_js_err(e);
                        if let Ok(val) = js_bridge::js_lna_query_permissions().await {
                            if let Some(json) = val.as_string() {
                                if let Ok(snap) =
                                    serde_json::from_str::<network::LnaPermissionSnapshot>(&json)
                                {
                                    shared.borrow_mut().apply_lna_snapshot(&snap);
                                }
                            }
                        }
                        let mut st = shared.borrow_mut();
                        st.lna_requesting = false;
                        st.status_message = "Local network blocked".to_string();
                        st.last_error = Some(err_msg);
                    }
                }
                ctx.request_repaint();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (settings, ctx);
        }
    }

    pub fn refresh_paired_usb(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let shared = self.shared.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(list) = webusb::io::list_paired().await {
                    let probe_targets: Vec<UsbDeviceInfo> = {
                        let mut st = shared.borrow_mut();
                        let sel_still_live = st
                            .selected_usb_id
                            .map(|id| list.iter().any(|d| d.id == id))
                            .unwrap_or(false);
                        if !sel_still_live {
                            st.selected_usb_id = list.first().map(|d| d.id);
                        }

                        // Drop stale USB detections whose USB IDs are no longer attached
                        st.detected_devices.retain(|det| {
                            det.usb_id
                                .map(|uid| list.iter().any(|d| d.id == uid))
                                .unwrap_or(true)
                        });
                        if !list.iter().any(|d| SourceKind::SdrplayUsb.matches_usb_device(d)) {
                            st.detected_sdrplay = None;
                        }

                        let can_probe = !st.running && !st.connecting;
                        let mut targets = Vec::new();

                        for dev in &list {
                            let already_probed = st
                                .detected_devices
                                .iter()
                                .find(|det| det.usb_id == Some(dev.id))
                                .map(|det| {
                                    det.vid == dev.vendor_id
                                        && det.pid == dev.product_id
                                        && (det.serial == dev.serial_number
                                            || dev.serial_number.is_empty())
                                        && det.probed
                                })
                                .unwrap_or(false);

                            if !already_probed {
                                if let Some(basic) = autodetect::detect_usb_basic(dev) {
                                    let needs_async_probe = !basic.probed;
                                    st.record_detected_device(basic);
                                    if can_probe && needs_async_probe {
                                        targets.push(dev.clone());
                                    }
                                }
                            }
                        }

                        st.paired_usb_devices = list;
                        st.refresh_funcube_audio_detection();
                        targets
                    };

                    for dev in probe_targets {
                        if let Some(probed) = autodetect::probe_usb_device_passive(&dev).await {
                            let mut st = shared.borrow_mut();
                            if !st.running && !st.connecting {
                                st.record_detected_device(probed);
                            }
                        }
                    }
                }
            });
        }
    }

    pub fn refresh_paired_hid(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let shared = self.shared.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(val) = js_bridge::js_webhid_list_paired().await {
                    if let Some(json) = val.as_string() {
                        if let Ok(list) = serde_json::from_str::<Vec<HidDeviceInfo>>(&json) {
                            let mut st = shared.borrow_mut();
                            st.funcube_hid_label = list.first().map(|d| {
                                if d.product_name.trim().is_empty() {
                                    webusb::funcube::variant_name(d.vendor_id, d.product_id)
                                        .to_string()
                                } else {
                                    d.product_name.clone()
                                }
                            });
                            st.paired_hid_devices = list;
                            st.refresh_funcube_audio_detection();
                        }
                    }
                }
            });
        }
    }

    pub fn refresh_audio_iq_inputs(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let shared = self.shared.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(val) = js_bridge::js_audio_iq_list_inputs().await {
                    if let Some(json) = val.as_string() {
                        if let Ok(list) = serde_json::from_str::<Vec<AudioIqInputInfo>>(&json) {
                            let mut st = shared.borrow_mut();
                            st.audio_iq_inputs = list;
                            st.refresh_funcube_audio_detection();
                        }
                    }
                }
            });
        }
    }

    pub fn pair_funcube_hid(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let shared = self.shared.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match js_bridge::js_webhid_pair_funcube().await {
                    Ok(val) => {
                        let name = val
                            .as_string()
                            .unwrap_or_else(|| "FUNcube Dongle".to_string());
                        {
                            let mut st = shared.borrow_mut();
                            st.last_error = None;
                            st.status_message = format!("Detected {name} (WebHID)");
                            st.funcube_hid_label = Some(name);
                            st.pending_autodetect_kind = Some(SourceKind::FuncubeAudioUsb);
                        }
                        if let Ok(hval) = js_bridge::js_webhid_list_paired().await {
                            if let Some(json) = hval.as_string() {
                                if let Ok(list) = serde_json::from_str::<Vec<HidDeviceInfo>>(&json)
                                {
                                    let mut st = shared.borrow_mut();
                                    st.paired_hid_devices = list;
                                    st.refresh_funcube_audio_detection();
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let msg = js_bridge::format_js_err(e);
                        if !msg.contains("No FUNcube") && !msg.contains("NotFoundError") {
                            shared.borrow_mut().last_error = Some(msg);
                        }
                    }
                }
            });
        }
    }

    pub fn pair_usb_device(&self, kind: SourceKind) {
        #[cfg(target_arch = "wasm32")]
        {
            let shared = self.shared.clone();
            // Include all supported SDR USB filters so Chrome shows any connected SDR
            // even if a different source is currently selected in the dropdown.
            let filters = webusb::all_filters_json();
            Self::pair_with_filters(shared, filters, Some(kind));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = kind;
        }
    }

    pub fn auto_detect_usb_device(&self) {
        self.refresh_paired_usb();
        self.refresh_paired_hid();
        self.refresh_audio_iq_inputs();
        #[cfg(target_arch = "wasm32")]
        {
            let shared = self.shared.clone();
            if js_bridge::js_webusb_supported() {
                let filters = webusb::all_filters_json();
                Self::pair_with_filters(shared, filters, None);
            } else if js_bridge::js_webhid_supported() {
                self.pair_funcube_hid();
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn pair_with_filters(
        shared: Rc<RefCell<SharedHardwareState>>,
        filters: String,
        requested_kind: Option<SourceKind>,
    ) {
        // Call navigator.usb.requestDevice synchronously inside the caller's user-gesture frame
        // BEFORE spawn_local defers to an async microtask so Android Chrome never loses user activation.
        let pick_promise = webusb::io::request_device_sync_promise(&filters);
        wasm_bindgen_futures::spawn_local(async move {
            match webusb::io::await_device_promise(pick_promise).await {
                Ok(dev) => {
                    let detected_kind =
                        SourceKind::detect_from_usb(&dev).or(requested_kind);

                    // Passive, strictly read-only board probe across all supported SDR families
                    let probed_info = autodetect::probe_usb_device_passive(&dev).await;

                    let mut st = shared.borrow_mut();
                    st.last_error = None;
                    st.selected_usb_id = Some(dev.id);
                    if let Some(existing) =
                        st.paired_usb_devices.iter_mut().find(|d| d.id == dev.id)
                    {
                        *existing = dev.clone();
                    } else {
                        st.paired_usb_devices.push(dev.clone());
                    }

                    if let Some(k) = detected_kind {
                        if requested_kind != Some(k) {
                            st.pending_autodetect_kind = Some(k);
                        }
                    }

                    if let Some(det) = probed_info {
                        let sn_part = if det.serial.is_empty() {
                            String::new()
                        } else {
                            format!(" [SN {}]", det.serial)
                        };
                        st.status_message = format!(
                            "Detected {}{} ({})",
                            det.model_name, sn_part, det.state_badge
                        );
                        st.record_detected_device(det);
                    } else {
                        st.status_message = format!("Paired {}", dev.display_label());
                    }
                    st.refresh_funcube_audio_detection();
                }
                Err(err) => {
                    log::warn!("[TekkSDR WebUSB] Pair error: {err}");
                    if !err.contains("No device selected") && !err.contains("NotFoundError") {
                        shared.borrow_mut().last_error = Some(err);
                    }
                }
            }
        });
    }

    pub fn disconnect_usb_device(&self, kind: SourceKind) {
        let target_id = {
            let mut st = self.shared.borrow_mut();
            if st.running || st.connecting {
                st.stop_flag = true;
                st.connecting = false;
            }
            let chosen = st
                .selected_usb_id
                .filter(|&id| {
                    st.paired_usb_devices
                        .iter()
                        .any(|d| d.id == id && kind.matches_usb_device(d))
                })
                .or_else(|| {
                    st.paired_usb_devices
                        .iter()
                        .find(|d| kind.matches_usb_device(d))
                        .map(|d| d.id)
                });

            if let Some(id) = chosen {
                st.paired_usb_devices.retain(|d| d.id != id);
                st.detected_devices.retain(|d| d.usb_id != Some(id));
                st.selected_usb_id = st
                    .paired_usb_devices
                    .iter()
                    .find(|d| kind.matches_usb_device(d))
                    .or_else(|| st.paired_usb_devices.first())
                    .map(|d| d.id);
                if kind == SourceKind::SdrplayUsb
                    && !st
                        .paired_usb_devices
                        .iter()
                        .any(|d| SourceKind::SdrplayUsb.matches_usb_device(d))
                {
                    st.detected_sdrplay = None;
                }
            }
            st.last_error = None;
            st.status_message = "Disconnected USB device".to_string();
            chosen
        };

        #[cfg(target_arch = "wasm32")]
        if let Some(dev_id) = target_id {
            wasm_bindgen_futures::spawn_local(async move {
                webusb::io::disconnect(dev_id).await;
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = target_id;
        }
    }

    pub fn send_center_freq(&self, freq_hz: u64) {
        let mut st = self.shared.borrow_mut();
        if st.running {
            st.live_commands
                .retain(|c| !matches!(c, LiveCommand::SetCenterFreq(_)));
            st.live_commands.push_back(LiveCommand::SetCenterFreq(freq_hz));
        }
    }

    pub fn send_gain_update(&self, settings: &SourceSettings) {
        let mut st = self.shared.borrow_mut();
        if st.running {
            st.live_commands
                .retain(|c| !matches!(c, LiveCommand::UpdateGains(_)));
            st.live_commands
                .push_back(LiveCommand::UpdateGains(settings.clone()));
        }
    }

    pub fn stop(&self) {
        let mut st = self.shared.borrow_mut();
        st.stop_flag = true;
        st.connecting = false;
        st.status_message = "Stopping...".to_string();
    }

    pub fn start(&self, settings: SourceSettings, center_freq_hz: u64, ctx: egui::Context) {
        let needs_immediate_usb_chooser = {
            let mut st = self.shared.borrow_mut();
            if st.running || st.connecting {
                return;
            }
            let has_matching_paired = st
                .paired_usb_devices
                .iter()
                .any(|d| settings.kind.matches_usb_device(d));
            st.stop_flag = false;
            st.connecting = true;
            st.last_error = None;
            st.effective_sample_rate_hz = settings.sample_rate_hz;
            st.iq_chunks.clear();
            st.live_commands.clear();
            st.status_message = format!("Connecting to {}...", settings.kind.label());
            settings.kind.is_webusb() && !has_matching_paired
        };

        #[cfg(target_arch = "wasm32")]
        {
            // When no matching USB SDR is paired yet, invoke navigator.usb.requestDevice
            // synchronously right inside the Play button's user-activation frame (zero prior await).
            let pre_requested_usb = if needs_immediate_usb_chooser {
                let filters = webusb::all_filters_json();
                Some(webusb::io::request_device_sync_promise(&filters))
            } else {
                None
            };
            let shared = self.shared.clone();
            wasm_bindgen_futures::spawn_local(async move {
                log::info!(
                    "[TekkSDR] Starting source {:?} at {:.6} MHz ({} S/s)",
                    settings.kind,
                    center_freq_hz as f64 / 1e6,
                    settings.sample_rate_hz
                );
                let res = if settings.kind.is_webusb() {
                    wasm_runners::run_webusb_session(
                        shared.clone(),
                        settings,
                        center_freq_hz,
                        ctx.clone(),
                        pre_requested_usb,
                    )
                    .await
                } else if settings.kind.is_funcube_audio() {
                    wasm_runners::run_funcube_audio_session(
                        shared.clone(),
                        settings,
                        center_freq_hz,
                        ctx.clone(),
                    )
                    .await
                } else {
                    wasm_runners::run_network_session(
                        shared.clone(),
                        settings,
                        center_freq_hz,
                        ctx.clone(),
                    )
                    .await
                };

                let refreshed_after = if matches!(
                    &res,
                    Err(e) if e.starts_with(webusb::sdrplay::RSP_RAM_BOOTED_PREFIX)
                ) {
                    Some(webusb::io::list_paired().await.unwrap_or_default())
                } else {
                    None
                };

                let mut st = shared.borrow_mut();
                st.running = false;
                st.connecting = false;
                st.active_transport_label = "Idle".to_string();
                if let Err(err) = res {
                    if let Some(sn) = err.strip_prefix(webusb::sdrplay::RSP_RAM_BOOTED_PREFIX) {
                        if let Some(list) = refreshed_after {
                            st.paired_usb_devices = list;
                            st.selected_usb_id = st
                                .paired_usb_devices
                                .iter()
                                .find(|d| SourceKind::SdrplayUsb.matches_usb_device(d))
                                .map(|d| d.id);
                        }
                        log::info!(
                            "[SDRplay] RSP RAM firmware ready (SN {sn}) - click Play to connect"
                        );
                        st.last_error = None;
                        st.status_message =
                            format!("RSP RAM firmware ready (SN {sn}) - click Play to connect");
                    } else {
                        log::error!("[TekkSDR] Stream ended with error: {err}");
                        st.status_message = "Error".to_string();
                        st.last_error = Some(err);
                    }
                } else {
                    log::info!("[TekkSDR] Stream stopped cleanly.");
                    st.status_message = "Stopped".to_string();
                }
                ctx.request_repaint();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (needs_immediate_usb_chooser, center_freq_hz, ctx);
            let mut st = self.shared.borrow_mut();
            st.connecting = false;
            st.last_error = Some("Hardware streaming runs in WebAssembly browser target.".into());
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_runners {
    use std::cell::RefCell;
    use std::rc::Rc;

    use num_complex::Complex32;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;

    use super::{
        js_bridge, network, webusb, LiveCommand, SharedHardwareState, SourceKind, SourceSettings,
    };

    async fn resolve_usb_device(
        shared: &Rc<RefCell<SharedHardwareState>>,
        kind: SourceKind,
        pre_requested: Option<js_sys::Promise>,
    ) -> Result<webusb::UsbDeviceInfo, String> {
        if let Some(promise) = pre_requested {
            return store_requested_usb_device(
                shared,
                webusb::io::await_device_promise(promise).await,
            );
        }
        // Replace paired_usb_devices with live browser handles so disconnected/reset IDs never linger
        if let Ok(list) = webusb::io::list_paired().await {
            let mut st = shared.borrow_mut();
            let sel_valid = st
                .selected_usb_id
                .map(|id| list.iter().any(|d| d.id == id))
                .unwrap_or(false);
            if !sel_valid {
                st.selected_usb_id = list
                    .iter()
                    .find(|d| kind.matches_usb_device(d))
                    .or_else(|| list.first())
                    .map(|d| d.id);
            }
            st.paired_usb_devices = list;
        }
        {
            let st = shared.borrow();
            if let Some(sel) = st.selected_usb_id {
                if let Some(found) = st
                    .paired_usb_devices
                    .iter()
                    .find(|d| d.id == sel && kind.matches_usb_device(d))
                {
                    return Ok(found.clone());
                }
            }
            if let Some(matching) = st
                .paired_usb_devices
                .iter()
                .find(|d| kind.matches_usb_device(d))
            {
                return Ok(matching.clone());
            }
        }
        request_and_store_usb_device(shared, kind).await
    }

    fn store_requested_usb_device(
        shared: &Rc<RefCell<SharedHardwareState>>,
        res: Result<webusb::UsbDeviceInfo, String>,
    ) -> Result<webusb::UsbDeviceInfo, String> {
        match res {
            Ok(dev) => {
                let id = dev.id;
                let basic = super::autodetect::detect_usb_basic(&dev);
                let mut st = shared.borrow_mut();
                st.selected_usb_id = Some(id);
                if let Some(existing) = st.paired_usb_devices.iter_mut().find(|d| d.id == id) {
                    *existing = dev.clone();
                } else {
                    st.paired_usb_devices.push(dev.clone());
                }
                if let Some(det) = basic {
                    st.record_detected_device(det);
                }
                Ok(dev)
            }
            Err(err) => {
                if err.contains("No device selected") || err.contains("NotFoundError") {
                    Err("No WebUSB SDR selected. Plug in your USB SDR via OTG/USB and tap Play or 'Pair USB SDR'.".to_string())
                } else {
                    Err(err)
                }
            }
        }
    }

    async fn request_and_store_usb_device(
        shared: &Rc<RefCell<SharedHardwareState>>,
        _kind: SourceKind,
    ) -> Result<webusb::UsbDeviceInfo, String> {
        let filters = webusb::all_filters_json();
        store_requested_usb_device(shared, webusb::io::request_device(&filters).await)
    }

    fn is_stale_usb_handle_error(err: &str) -> bool {
        let lower = err.to_ascii_lowercase();
        lower.contains("the device was disconnected")
            || lower.contains("handle not found")
            || lower.contains("no device found")
    }

    pub async fn run_webusb_session(
        shared: Rc<RefCell<SharedHardwareState>>,
        mut settings: SourceSettings,
        initial_freq_hz: u64,
        ctx: egui::Context,
        pre_requested: Option<js_sys::Promise>,
    ) -> Result<(), String> {
        let dev_info = resolve_usb_device(&shared, settings.kind, pre_requested).await?;
        if let Some(actual_kind) = SourceKind::detect_from_usb(&dev_info) {
            if actual_kind != settings.kind {
                if let Some(det) = super::autodetect::detect_usb_basic(&dev_info) {
                    super::autodetect::apply_detected_preset(&mut settings, &det);
                    let mut st = shared.borrow_mut();
                    st.pending_autodetect_kind = Some(actual_kind);
                    st.effective_sample_rate_hz = settings.sample_rate_hz;
                    st.record_detected_device(det);
                } else {
                    settings.sample_rate_hz = actual_kind.default_sample_rate_hz();
                    let mut st = shared.borrow_mut();
                    st.pending_autodetect_kind = Some(actual_kind);
                    st.effective_sample_rate_hz = settings.sample_rate_hz;
                }
                settings.kind = actual_kind;
                ctx.request_repaint();
                if actual_kind == SourceKind::FuncubeAudioUsb {
                    return run_funcube_audio_session(shared, settings, initial_freq_hz, ctx)
                        .await;
                }
            }
        }
        let dev_id = dev_info.id;
        let _ = js_bridge::js_webusb_acquire_stream_owner(dev_id).await;
        let res = run_webusb_session_inner(
            shared.clone(),
            settings.clone(),
            initial_freq_hz,
            ctx.clone(),
            dev_info,
        )
        .await;
        js_bridge::js_webusb_set_stream_owner(dev_id, false);

        match res {
            Err(ref err) if is_stale_usb_handle_error(err) => {
                log::warn!(
                    "[WebUSB] Stale/disconnected USB handle id={dev_id} ({err}); evicting and prompting re-pair..."
                );
                js_bridge::js_webusb_stop_bulk_stream(dev_id);
                webusb::io::evict(dev_id).await;
                {
                    let mut st = shared.borrow_mut();
                    st.paired_usb_devices.retain(|d| d.id != dev_id);
                    if st.selected_usb_id == Some(dev_id) {
                        st.selected_usb_id = None;
                    }
                    st.status_message =
                        "USB device reconnected - select it in Chrome chooser...".to_string();
                }
                ctx.request_repaint();

                let fresh_dev = request_and_store_usb_device(&shared, settings.kind).await?;
                let fresh_id = fresh_dev.id;
                let _ = js_bridge::js_webusb_acquire_stream_owner(fresh_id).await;
                let retry_res = run_webusb_session_inner(
                    shared,
                    settings,
                    initial_freq_hz,
                    ctx,
                    fresh_dev,
                )
                .await;
                js_bridge::js_webusb_set_stream_owner(fresh_id, false);
                if retry_res.is_err() {
                    js_bridge::js_webusb_stop_bulk_stream(fresh_id);
                    webusb::io::close(fresh_id).await;
                }
                retry_res
            }
            Err(_) => {
                js_bridge::js_webusb_stop_bulk_stream(dev_id);
                webusb::io::close(dev_id).await;
                res
            }
            Ok(()) => Ok(()),
        }
    }

    async fn run_webusb_session_inner(
        shared: Rc<RefCell<SharedHardwareState>>,
        settings: SourceSettings,
        initial_freq_hz: u64,
        ctx: egui::Context,
        dev_info: webusb::UsbDeviceInfo,
    ) -> Result<(), String> {
        let dev_id = dev_info.id;
        let vid = dev_info.vendor_id;
        let pid = dev_info.product_id;

        match settings.kind {
            SourceKind::RtlSdrUsb => {
                let mut dev = webusb::rtlsdr::driver::RtlSdrUsb::open(dev_id).await?;
                dev.set_sample_rate(settings.sample_rate_hz).await?;
                if settings.ppm_correction != 0 {
                    dev.set_ppm_correction(settings.ppm_correction).await?;
                }
                dev.set_center_freq(initial_freq_hz).await?;
                dev.set_tuner_gain(
                    settings.rtl_tuner_agc,
                    settings.rtl_digital_agc,
                    settings.rtl_gain_tenths_db,
                )
                .await?;
                if settings.bias_tee {
                    let _ = dev.set_bias_tee(true).await;
                }
                dev.reset_buffer().await?;

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.active_transport_label =
                        format!("WebUSB Bulk ({})", dev.tuner_name);
                    st.status_message = format!("Streaming RTL-SDR ({})", dev.tuner_name);
                }
                ctx.request_repaint();

                let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let shared_usb_cb = shared.clone();
                let ctx_usb_cb = ctx.clone();
                let on_usb_chunk = Closure::<dyn FnMut(js_sys::Uint8Array)>::new(
                    move |arr: js_sys::Uint8Array| {
                        let bytes = arr.to_vec();
                        if !bytes.is_empty() {
                            let mut iq = Vec::new();
                            webusb::rtlsdr::convert_u8_iq(&bytes, &mut iq);
                            shared_usb_cb.borrow_mut().push_iq(iq, bytes.len());
                            ctx_usb_cb.request_repaint();
                        }
                    },
                );
                let err_usb_cb = stream_err.clone();
                let shared_usb_err = shared.clone();
                let ctx_usb_err = ctx.clone();
                let on_usb_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
                    *err_usb_cb.borrow_mut() = Some(msg);
                    shared_usb_err.borrow_mut().stop_flag = true;
                    ctx_usb_err.request_repaint();
                });

                // Pipeline 6 concurrent 64 KB Bulk IN URBs for zero-gap 4.8+ MB/s streaming
                js_bridge::js_webusb_start_bulk_stream(
                    dev.dev_id,
                    dev.bulk_in_ep,
                    65_536,
                    6,
                    on_usb_chunk.as_ref().unchecked_ref(),
                    on_usb_err.as_ref().unchecked_ref(),
                );

                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                let _ = dev.set_center_freq(f).await;
                            }
                            LiveCommand::UpdateGains(s) => {
                                let _ = dev.set_ppm_correction(s.ppm_correction).await;
                                let _ = dev
                                    .set_tuner_gain(
                                        s.rtl_tuner_agc,
                                        s.rtl_digital_agc,
                                        s.rtl_gain_tenths_db,
                                    )
                                    .await;
                                let _ = dev.set_bias_tee(s.bias_tee).await;
                            }
                        }
                    }
                    sleep_ms(20).await;
                }

                js_bridge::js_webusb_stop_bulk_stream(dev.dev_id);
                drop(on_usb_chunk);
                drop(on_usb_err);
                if settings.bias_tee {
                    let _ = dev.set_bias_tee(false).await;
                }
                webusb::io::close(dev_id).await;
                if let Some(e) = stream_err.borrow_mut().take() {
                    return Err(e);
                }
                Ok(())
            }

            SourceKind::HackRfUsb => {
                let dev = webusb::hackrf::driver::HackRfUsb::open(dev_id).await?;
                dev.set_sample_rate(settings.sample_rate_hz).await?;
                dev.set_center_freq(initial_freq_hz).await?;
                dev.set_lna_gain(settings.hackrf_lna_db).await?;
                dev.set_vga_gain(settings.hackrf_vga_db).await?;
                dev.set_amp_enable(settings.hackrf_amp_enable).await?;
                dev.set_bias_tee(settings.bias_tee).await?;
                dev.set_rx_mode(true).await?;

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.active_transport_label = "WebUSB Bulk (HackRF)".to_string();
                    st.status_message = "Streaming HackRF One via WebUSB".to_string();
                }
                ctx.request_repaint();

                let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let shared_cb = shared.clone();
                let ctx_cb = ctx.clone();
                let on_usb_chunk =
                    Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
                        let bytes = arr.to_vec();
                        if !bytes.is_empty() {
                            let mut iq = Vec::new();
                            webusb::hackrf::convert_i8_iq(&bytes, &mut iq);
                            if !iq.is_empty() {
                                shared_cb.borrow_mut().push_iq(iq, bytes.len());
                                ctx_cb.request_repaint();
                            }
                        }
                    });
                let err_cb = stream_err.clone();
                let shared_err = shared.clone();
                let ctx_err = ctx.clone();
                let on_usb_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
                    *err_cb.borrow_mut() = Some(msg);
                    shared_err.borrow_mut().stop_flag = true;
                    ctx_err.request_repaint();
                });

                // Pipeline 6 concurrent Bulk IN URBs (automatically capped to 16 KB on Android OTG)
                js_bridge::js_webusb_start_bulk_stream(
                    dev.dev_id,
                    dev.bulk_in_ep,
                    65_536,
                    6,
                    on_usb_chunk.as_ref().unchecked_ref(),
                    on_usb_err.as_ref().unchecked_ref(),
                );

                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                let _ = dev.set_center_freq(f).await;
                            }
                            LiveCommand::UpdateGains(s) => {
                                let _ = dev.set_lna_gain(s.hackrf_lna_db).await;
                                let _ = dev.set_vga_gain(s.hackrf_vga_db).await;
                                let _ = dev.set_amp_enable(s.hackrf_amp_enable).await;
                                let _ = dev.set_bias_tee(s.bias_tee).await;
                            }
                        }
                    }
                    sleep_ms(20).await;
                }

                js_bridge::js_webusb_stop_bulk_stream(dev.dev_id);
                drop(on_usb_chunk);
                drop(on_usb_err);
                let _ = dev.set_rx_mode(false).await;
                let _ = dev.set_bias_tee(false).await;
                webusb::io::close(dev_id).await;
                if let Some(e) = stream_err.borrow_mut().take() {
                    return Err(e);
                }
                Ok(())
            }

            SourceKind::AirspyUsb => {
                let dev = webusb::airspy::driver::AirspyUsb::open(dev_id).await?;
                let actual_sr = dev.set_sample_rate(settings.sample_rate_hz).await?;
                dev.set_gains(
                    settings.airspy_lna_agc,
                    settings.airspy_mixer_agc,
                    settings.airspy_lna_gain,
                    settings.airspy_mixer_gain,
                    settings.airspy_vga_gain,
                )
                .await?;
                let _ = dev.set_bias_tee(settings.bias_tee).await;
                dev.start_rx().await?;
                dev.set_center_freq(initial_freq_hz).await?;
                let _ = dev
                    .set_gains(
                        settings.airspy_lna_agc,
                        settings.airspy_mixer_agc,
                        settings.airspy_lna_gain,
                        settings.airspy_mixer_gain,
                        settings.airspy_vga_gain,
                    )
                    .await;

                let model_tag = if dev.fw_version.to_ascii_lowercase().contains("mini")
                    || dev.supported_rates.contains(&3_000_000)
                {
                    "Airspy Mini"
                } else {
                    "Airspy R2"
                };

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.effective_sample_rate_hz = actual_sr;
                    st.active_transport_label =
                        format!("WebUSB Bulk ({model_tag} {:.2} MS/s)", actual_sr as f64 / 1e6);
                    st.status_message = if dev.fw_version.is_empty() {
                        format!("Streaming {model_tag} via WebUSB")
                    } else {
                        format!("Streaming {model_tag} ({})", dev.fw_version)
                    };
                }
                ctx.request_repaint();

                let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let shared_cb = shared.clone();
                let ctx_cb = ctx.clone();
                let mut ddc = webusb::airspy::AirspyHalfbandDdc::default();
                let on_usb_chunk =
                    Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
                        let bytes = arr.to_vec();
                        if !bytes.is_empty() {
                            let mut iq = Vec::new();
                            ddc.process_u16_le_bytes(&bytes, &mut iq);
                            if !iq.is_empty() {
                                shared_cb.borrow_mut().push_iq(iq, bytes.len());
                                ctx_cb.request_repaint();
                            }
                        }
                    });
                let err_cb = stream_err.clone();
                let shared_err = shared.clone();
                let ctx_err = ctx.clone();
                let on_usb_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
                    *err_cb.borrow_mut() = Some(msg);
                    shared_err.borrow_mut().stop_flag = true;
                    ctx_err.request_repaint();
                });

                // Pipeline 6 concurrent 128 KB Bulk IN URBs for zero-gap 12-40 MB/s Airspy streaming
                js_bridge::js_webusb_start_bulk_stream(
                    dev.dev_id,
                    dev.bulk_in_ep,
                    131_072,
                    6,
                    on_usb_chunk.as_ref().unchecked_ref(),
                    on_usb_err.as_ref().unchecked_ref(),
                );

                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                let _ = dev.set_center_freq(f).await;
                            }
                            LiveCommand::UpdateGains(s) => {
                                let _ = dev
                                    .set_gains(
                                        s.airspy_lna_agc,
                                        s.airspy_mixer_agc,
                                        s.airspy_lna_gain,
                                        s.airspy_mixer_gain,
                                        s.airspy_vga_gain,
                                    )
                                    .await;
                                let _ = dev.set_bias_tee(s.bias_tee).await;
                            }
                        }
                    }
                    sleep_ms(20).await;
                }

                js_bridge::js_webusb_stop_bulk_stream(dev.dev_id);
                drop(on_usb_chunk);
                drop(on_usb_err);
                let _ = dev.set_rx_mode(false).await;
                if settings.bias_tee {
                    let _ = dev.set_bias_tee(false).await;
                }
                webusb::io::close(dev_id).await;
                if let Some(e) = stream_err.borrow_mut().take() {
                    return Err(e);
                }
                Ok(())
            }

            SourceKind::PlutoSdrUsb => {
                let mut dev = webusb::plutosdr::driver::PlutoSdrUsb::open(dev_id).await?;
                dev.configure_ad9361(
                    initial_freq_hz,
                    settings.sample_rate_hz,
                    settings.pluto_agc,
                    settings.pluto_gain_db,
                )
                .await?;
                dev.open_rx_buffer(16_384).await?;

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.active_transport_label = "WebUSB IIOD (AD9361)".to_string();
                    st.status_message = "Streaming ADALM-Pluto via WebUSB".to_string();
                }

                let mut iq_buf = Vec::new();
                let mut cur_freq = initial_freq_hz;
                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                cur_freq = f;
                                let _ = dev
                                    .configure_ad9361(
                                        cur_freq,
                                        settings.sample_rate_hz,
                                        settings.pluto_agc,
                                        settings.pluto_gain_db,
                                    )
                                    .await;
                            }
                            LiveCommand::UpdateGains(s) => {
                                let _ = dev
                                    .configure_ad9361(
                                        cur_freq,
                                        s.sample_rate_hz,
                                        s.pluto_agc,
                                        s.pluto_gain_db,
                                    )
                                    .await;
                            }
                        }
                    }

                    let bytes = dev.read_rx_chunk(65_536).await?;
                    if !bytes.is_empty() {
                        webusb::plutosdr::convert_ad9361_i16_iq(&bytes, &mut iq_buf);
                        shared
                            .borrow_mut()
                            .push_iq(std::mem::take(&mut iq_buf), bytes.len());
                        ctx.request_repaint();
                    }
                }
                dev.close_rx_buffer().await;
                webusb::io::close(dev_id).await;
                Ok(())
            }

            SourceKind::Rx888Usb => {
                let mut dev = webusb::rx888::driver::Rx888Usb::open(
                    dev_id,
                    vid,
                    pid,
                    settings.sample_rate_hz,
                )
                .await?;
                let nco_hz = dev.set_center_freq(initial_freq_hz).await?;
                let mut active_cfg = settings.clone();
                dev.update_gains_and_gpio(
                    active_cfg.rx888_hf_att_db,
                    active_cfg.rx888_if_gain_idx,
                    active_cfg.rx888_vhf_lna_idx,
                    active_cfg.rx888_dither,
                    active_cfg.rx888_randomizer,
                    active_cfg.rx888_pga,
                    active_cfg.bias_tee,
                )
                .await?;
                dev.start_stream().await?;

                let ddc = Rc::new(RefCell::new(webusb::rx888::Rx888RealToIqDdc::new(
                    dev.adc_rate_hz,
                    settings.sample_rate_hz,
                    nco_hz,
                    active_cfg.rx888_randomizer,
                )));

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.active_transport_label = format!(
                        "WebUSB FX3 ({} - {} MS/s ADC)",
                        dev.model.name(),
                        dev.adc_rate_hz / 1_000_000
                    );
                    st.status_message = format!("Streaming {} via WebUSB", dev.model.name());
                }
                ctx.request_repaint();

                let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let shared_cb = shared.clone();
                let ctx_cb = ctx.clone();
                let ddc_cb = ddc.clone();
                let on_usb_chunk =
                    Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
                        let bytes = arr.to_vec();
                        if !bytes.is_empty() {
                            let mut iq = Vec::new();
                            ddc_cb.borrow_mut().process_i16_le_bytes(&bytes, &mut iq);
                            if !iq.is_empty() {
                                shared_cb.borrow_mut().push_iq(iq, bytes.len());
                                ctx_cb.request_repaint();
                            }
                        }
                    });
                let err_cb = stream_err.clone();
                let shared_err = shared.clone();
                let ctx_err = ctx.clone();
                let on_usb_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
                    *err_cb.borrow_mut() = Some(msg);
                    shared_err.borrow_mut().stop_flag = true;
                    ctx_err.request_repaint();
                });

                // Pipeline 6 x 128 KB USB 3.0 FX3 Bulk IN transfers for 32/64 MS/s real ADC throughput
                js_bridge::js_webusb_start_bulk_stream(
                    dev.dev_id,
                    dev.bulk_in_ep,
                    131_072,
                    6,
                    on_usb_chunk.as_ref().unchecked_ref(),
                    on_usb_err.as_ref().unchecked_ref(),
                );

                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                let prev_vhf = dev.vhf_mode;
                                if let Ok(new_nco) = dev.set_center_freq(f).await {
                                    ddc.borrow_mut().set_nco_freq(new_nco);
                                    if dev.vhf_mode != prev_vhf {
                                        let _ = dev
                                            .update_gains_and_gpio(
                                                active_cfg.rx888_hf_att_db,
                                                active_cfg.rx888_if_gain_idx,
                                                active_cfg.rx888_vhf_lna_idx,
                                                active_cfg.rx888_dither,
                                                active_cfg.rx888_randomizer,
                                                active_cfg.rx888_pga,
                                                active_cfg.bias_tee,
                                            )
                                            .await;
                                    }
                                }
                            }
                            LiveCommand::UpdateGains(s) => {
                                active_cfg = s;
                                ddc.borrow_mut()
                                    .set_derandomize(active_cfg.rx888_randomizer);
                                let _ = dev
                                    .update_gains_and_gpio(
                                        active_cfg.rx888_hf_att_db,
                                        active_cfg.rx888_if_gain_idx,
                                        active_cfg.rx888_vhf_lna_idx,
                                        active_cfg.rx888_dither,
                                        active_cfg.rx888_randomizer,
                                        active_cfg.rx888_pga,
                                        active_cfg.bias_tee,
                                    )
                                    .await;
                            }
                        }
                    }
                    sleep_ms(20).await;
                }

                js_bridge::js_webusb_stop_bulk_stream(dev.dev_id);
                drop(on_usb_chunk);
                drop(on_usb_err);
                let _ = dev.stop_stream().await;
                if active_cfg.bias_tee {
                    let _ = dev
                        .update_gains_and_gpio(
                            active_cfg.rx888_hf_att_db,
                            active_cfg.rx888_if_gain_idx,
                            active_cfg.rx888_vhf_lna_idx,
                            active_cfg.rx888_dither,
                            active_cfg.rx888_randomizer,
                            active_cfg.rx888_pga,
                            false,
                        )
                        .await;
                }
                webusb::io::close(dev_id).await;
                if let Some(e) = stream_err.borrow_mut().take() {
                    return Err(e);
                }
                Ok(())
            }

            SourceKind::SdrplayUsb => {
                let mut settings = settings;
                let (mut dev, rebound_dev) = webusb::sdrplay::driver::SdrplayUsb::open(
                    &dev_info,
                    settings.sdrplay_prefer_isoc,
                )
                .await?;
                let live_model = webusb::sdrplay::SdrplayModel::from_vid_pid_serial(
                    dev.vid,
                    dev.pid,
                    &dev.serial,
                );
                settings.sanitize_for_sdrplay_model(live_model);
                {
                    let mut st = shared.borrow_mut();
                    if let Some(new_dev) = rebound_dev {
                        st.paired_usb_devices
                            .retain(|d| d.id != dev_id && d.id != new_dev.id);
                        st.selected_usb_id = Some(new_dev.id);
                        st.paired_usb_devices.push(new_dev);
                    }
                    st.detected_sdrplay = Some(webusb::sdrplay::SdrplayDetectedInfo {
                        vid: dev.vid,
                        pid: dev.pid,
                        model: live_model,
                        serial: dev.serial.clone(),
                        fw_state: if dev.fw_ours {
                            webusb::sdrplay::SdrplayFwState::Msi2500PpsRam
                        } else {
                            webusb::sdrplay::SdrplayFwState::NativeFw
                        },
                    });
                }
                let active_dev_id = dev.dev_id;
                if active_dev_id != dev_id {
                    js_bridge::js_webusb_set_stream_owner(dev_id, false);
                    let _ = js_bridge::js_webusb_acquire_stream_owner(active_dev_id).await;
                }

                let setup_res: Result<(), String> = async {
                    dev.set_sample_rate(settings.sample_rate_hz).await?;
                    dev.set_center_freq(
                        initial_freq_hz,
                        settings.sdrplay_antenna_port,
                        settings.bias_tee,
                        settings.sdrplay_fm_dab_notch,
                        settings.sdrplay_lna_enable,
                    )
                    .await?;
                    dev.set_gains_and_notches(
                        settings.sdrplay_gain_db,
                        settings.sdrplay_lna_enable,
                        settings.sdrplay_fm_dab_notch,
                        settings.bias_tee,
                        settings.sdrplay_antenna_port,
                    )
                    .await?;
                    dev.log_tuner_lock_status().await;
                    dev.select_streaming_alt().await?;
                    Ok(())
                }
                .await;
                if let Err(e) = setup_res {
                    js_bridge::js_webusb_set_stream_owner(active_dev_id, false);
                    webusb::io::close(active_dev_id).await;
                    return Err(e);
                }

                let mut cur_freq = initial_freq_hz;
                let mut active_cfg = settings.clone();
                let pkt_fmt = dev.format;
                let is_bulk_mode = !dev.use_isoc;
                let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let shared_cb = shared.clone();
                let ctx_cb = ctx.clone();
                let mut rem = Vec::<u8>::new();
                let on_usb_chunk =
                    Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
                        let incoming = arr.to_vec();
                        if incoming.is_empty() {
                            return;
                        }
                        let raw_len = incoming.len();
                        rem.extend_from_slice(&incoming);
                        if is_bulk_mode {
                            if let Some(phase) =
                                webusb::sdrplay::find_msi2500_block_phase(&rem, pkt_fmt)
                            {
                                if phase > 0 && phase <= rem.len() {
                                    rem.drain(..phase);
                                }
                            }
                        }
                        let aligned = (rem.len() / 1024) * 1024;
                        if aligned > 0 {
                            let mut iq = Vec::new();
                            webusb::sdrplay::unpack_msi2500_packets(&rem[..aligned], pkt_fmt, &mut iq);
                            rem.drain(..aligned);
                            if !iq.is_empty() {
                                shared_cb.borrow_mut().push_iq(iq, raw_len);
                                ctx_cb.request_repaint();
                            }
                        }
                    });
                let err_cb = stream_err.clone();
                let shared_err = shared.clone();
                let ctx_err = ctx.clone();
                let on_usb_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
                    *err_cb.borrow_mut() = Some(msg);
                    shared_err.borrow_mut().stop_flag = true;
                    ctx_err.request_repaint();
                });

                // Submit URBs before CMD_START_STREAMING (matches libmirisdr-6 mirisdr_read_async)
                if dev.use_isoc {
                    js_bridge::js_webusb_start_isoc_stream(
                        active_dev_id,
                        dev.isoc_in_ep,
                        dev.isoc_packet_size,
                        24,
                        4,
                        on_usb_chunk.as_ref().unchecked_ref(),
                        on_usb_err.as_ref().unchecked_ref(),
                    );
                } else {
                    js_bridge::js_webusb_start_bulk_stream(
                        active_dev_id,
                        dev.bulk_in_ep,
                        16_384,
                        6,
                        on_usb_chunk.as_ref().unchecked_ref(),
                        on_usb_err.as_ref().unchecked_ref(),
                    );
                }

                if let Err(e) = dev.start_stream().await {
                    js_bridge::js_webusb_stop_bulk_stream(active_dev_id);
                    drop(on_usb_chunk);
                    drop(on_usb_err);
                    js_bridge::js_webusb_set_stream_owner(active_dev_id, false);
                    webusb::io::close(active_dev_id).await;
                    return Err(e);
                }

                let mode_str = if dev.use_isoc { "Isochronous" } else { "Bulk" };
                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.active_transport_label =
                        format!("WebUSB {mode_str} ({})", dev.model_name);
                    st.status_message = if dev.serial.is_empty() {
                        format!("Streaming {} via WebUSB", dev.model_name)
                    } else {
                        format!("Streaming {} [{}]", dev.model_name, dev.serial)
                    };
                }
                ctx.request_repaint();

                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                cur_freq = f;
                                let _ = dev
                                    .set_center_freq(
                                        cur_freq,
                                        active_cfg.sdrplay_antenna_port,
                                        active_cfg.bias_tee,
                                        active_cfg.sdrplay_fm_dab_notch,
                                        active_cfg.sdrplay_lna_enable,
                                    )
                                    .await;
                                let _ = dev
                                    .set_gains_and_notches(
                                        active_cfg.sdrplay_gain_db,
                                        active_cfg.sdrplay_lna_enable,
                                        active_cfg.sdrplay_fm_dab_notch,
                                        active_cfg.bias_tee,
                                        active_cfg.sdrplay_antenna_port,
                                    )
                                    .await;
                            }
                            LiveCommand::UpdateGains(s) => {
                                let port_changed =
                                    s.sdrplay_antenna_port != active_cfg.sdrplay_antenna_port;
                                active_cfg = s;
                                if port_changed {
                                    let _ = dev
                                        .set_center_freq(
                                            cur_freq,
                                            active_cfg.sdrplay_antenna_port,
                                            active_cfg.bias_tee,
                                            active_cfg.sdrplay_fm_dab_notch,
                                            active_cfg.sdrplay_lna_enable,
                                        )
                                        .await;
                                }
                                let _ = dev
                                    .set_gains_and_notches(
                                        active_cfg.sdrplay_gain_db,
                                        active_cfg.sdrplay_lna_enable,
                                        active_cfg.sdrplay_fm_dab_notch,
                                        active_cfg.bias_tee,
                                        active_cfg.sdrplay_antenna_port,
                                    )
                                    .await;
                            }
                        }
                    }
                    sleep_ms(20).await;
                }

                js_bridge::js_webusb_stop_bulk_stream(active_dev_id);
                drop(on_usb_chunk);
                drop(on_usb_err);
                let _ = dev.stop_stream().await;
                js_bridge::js_webusb_set_stream_owner(active_dev_id, false);
                webusb::io::close(active_dev_id).await;
                if let Some(e) = stream_err.borrow_mut().take() {
                    return Err(e);
                }
                Ok(())
            }

            SourceKind::AirspyHfUsb => {
                let mut dev = webusb::airspyhf::driver::AirspyHfUsb::open(dev_id).await?;
                let actual_sr = dev.set_sample_rate(settings.sample_rate_hz).await?;
                let fine_shift = dev.set_center_freq(initial_freq_hz).await?;
                dev.set_gains(
                    settings.airspyhf_agc,
                    settings.airspyhf_agc_high,
                    settings.airspyhf_preamp,
                    settings.airspyhf_att_db,
                    settings.bias_tee,
                )
                .await?;
                dev.set_rx_mode(true).await?;

                let mut init_conv = webusb::airspyhf::AirspyHfIqConverter::default();
                init_conv.set_fine_shift(fine_shift, actual_sr, dev.filter_gain);
                let conv = Rc::new(RefCell::new(init_conv));

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.effective_sample_rate_hz = actual_sr;
                    st.active_transport_label = format!("WebUSB Bulk ({})", dev.version);
                    st.status_message = format!("Streaming {} via WebUSB", dev.version);
                }
                ctx.request_repaint();

                let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let shared_cb = shared.clone();
                let ctx_cb = ctx.clone();
                let conv_cb = conv.clone();
                let on_usb_chunk =
                    Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
                        let bytes = arr.to_vec();
                        if !bytes.is_empty() {
                            let mut iq = Vec::new();
                            conv_cb.borrow_mut().convert_im_re_i16(&bytes, &mut iq);
                            if !iq.is_empty() {
                                shared_cb.borrow_mut().push_iq(iq, bytes.len());
                                ctx_cb.request_repaint();
                            }
                        }
                    });
                let err_cb = stream_err.clone();
                let shared_err = shared.clone();
                let ctx_err = ctx.clone();
                let on_usb_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
                    *err_cb.borrow_mut() = Some(msg);
                    shared_err.borrow_mut().stop_flag = true;
                    ctx_err.request_repaint();
                });

                js_bridge::js_webusb_start_bulk_stream(
                    dev.dev_id,
                    dev.bulk_in_ep,
                    16_384,
                    4,
                    on_usb_chunk.as_ref().unchecked_ref(),
                    on_usb_err.as_ref().unchecked_ref(),
                );

                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                if let Ok(shift) = dev.set_center_freq(f).await {
                                    conv.borrow_mut().set_fine_shift(
                                        shift,
                                        actual_sr,
                                        dev.filter_gain,
                                    );
                                }
                            }
                            LiveCommand::UpdateGains(s) => {
                                let _ = dev
                                    .set_gains(
                                        s.airspyhf_agc,
                                        s.airspyhf_agc_high,
                                        s.airspyhf_preamp,
                                        s.airspyhf_att_db,
                                        s.bias_tee,
                                    )
                                    .await;
                            }
                        }
                    }
                    sleep_ms(20).await;
                }

                js_bridge::js_webusb_stop_bulk_stream(dev.dev_id);
                drop(on_usb_chunk);
                drop(on_usb_err);
                let _ = dev.set_rx_mode(false).await;
                webusb::io::close(dev_id).await;
                if let Some(e) = stream_err.borrow_mut().take() {
                    return Err(e);
                }
                Ok(())
            }

            SourceKind::BladeRfUsb => {
                let dev = webusb::bladerf::driver::BladeRfUsb::open(dev_id, vid, pid).await?;
                dev.set_sample_rate(settings.sample_rate_hz).await?;
                dev.set_center_freq(initial_freq_hz).await?;
                dev.set_gains_and_biastee(
                    settings.bladerf_agc,
                    settings.bladerf_gain_db,
                    settings.bias_tee,
                )
                .await?;
                dev.set_rx_enable(true).await?;

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.active_transport_label = format!("WebUSB FX3 ({})", dev.model_name);
                    st.status_message = format!("Streaming {} via WebUSB", dev.model_name);
                }
                ctx.request_repaint();

                let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let shared_cb = shared.clone();
                let ctx_cb = ctx.clone();
                let on_usb_chunk =
                    Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
                        let bytes = arr.to_vec();
                        if !bytes.is_empty() {
                            let mut iq = Vec::new();
                            webusb::bladerf::convert_sc16_q11_iq(&bytes, &mut iq);
                            if !iq.is_empty() {
                                shared_cb.borrow_mut().push_iq(iq, bytes.len());
                                ctx_cb.request_repaint();
                            }
                        }
                    });
                let err_cb = stream_err.clone();
                let shared_err = shared.clone();
                let ctx_err = ctx.clone();
                let on_usb_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
                    *err_cb.borrow_mut() = Some(msg);
                    shared_err.borrow_mut().stop_flag = true;
                    ctx_err.request_repaint();
                });

                js_bridge::js_webusb_start_bulk_stream(
                    dev.dev_id,
                    dev.sample_in_ep,
                    65_536,
                    6,
                    on_usb_chunk.as_ref().unchecked_ref(),
                    on_usb_err.as_ref().unchecked_ref(),
                );

                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                let _ = dev.set_center_freq(f).await;
                            }
                            LiveCommand::UpdateGains(s) => {
                                let _ = dev
                                    .set_gains_and_biastee(
                                        s.bladerf_agc,
                                        s.bladerf_gain_db,
                                        s.bias_tee,
                                    )
                                    .await;
                            }
                        }
                    }
                    sleep_ms(20).await;
                }

                js_bridge::js_webusb_stop_bulk_stream(dev.dev_id);
                drop(on_usb_chunk);
                drop(on_usb_err);
                let _ = dev.set_rx_enable(false).await;
                webusb::io::close(dev_id).await;
                if let Some(e) = stream_err.borrow_mut().take() {
                    return Err(e);
                }
                Ok(())
            }

            SourceKind::LimeSdrUsb => {
                let dev = webusb::limesdr::driver::LimeSdrUsb::open(dev_id, vid, pid).await?;
                let mut cur_freq = initial_freq_hz;
                let mut active_cfg = settings.clone();
                dev.configure_rx(
                    cur_freq,
                    active_cfg.sample_rate_hz,
                    active_cfg.limesdr_gain_db,
                    active_cfg.limesdr_lna_path,
                )
                .await?;
                let compressed_12bit = active_cfg.limesdr_12bit_compressed;
                dev.start_stream(compressed_12bit).await?;

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.active_transport_label = format!("WebUSB LMS64C ({})", dev.model_name);
                    st.status_message = format!("Streaming {} via WebUSB", dev.model_name);
                }
                ctx.request_repaint();

                let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let shared_cb = shared.clone();
                let ctx_cb = ctx.clone();
                let mut rem = Vec::<u8>::new();
                let on_usb_chunk =
                    Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
                        let incoming = arr.to_vec();
                        if incoming.is_empty() {
                            return;
                        }
                        let raw_len = incoming.len();
                        let buf: &[u8] = if rem.is_empty() && incoming.len() % 4096 == 0 {
                            &incoming
                        } else {
                            rem.extend_from_slice(&incoming);
                            &rem
                        };
                        let aligned = (buf.len() / 4096) * 4096;
                        if aligned > 0 {
                            let mut iq = Vec::new();
                            webusb::limesdr::unpack_lime_fpga_packets(
                                &buf[..aligned],
                                compressed_12bit,
                                &mut iq,
                            );
                            if !iq.is_empty() {
                                shared_cb.borrow_mut().push_iq(iq, raw_len);
                                ctx_cb.request_repaint();
                            }
                        }
                        if !rem.is_empty() && aligned > 0 {
                            rem.drain(..aligned);
                        }
                    });
                let err_cb = stream_err.clone();
                let shared_err = shared.clone();
                let ctx_err = ctx.clone();
                let on_usb_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
                    *err_cb.borrow_mut() = Some(msg);
                    shared_err.borrow_mut().stop_flag = true;
                    ctx_err.request_repaint();
                });

                js_bridge::js_webusb_start_bulk_stream(
                    dev.dev_id,
                    dev.stream_in_ep,
                    65_536,
                    6,
                    on_usb_chunk.as_ref().unchecked_ref(),
                    on_usb_err.as_ref().unchecked_ref(),
                );

                loop {
                    let cmds: Vec<LiveCommand> = {
                        let mut st = shared.borrow_mut();
                        if st.stop_flag {
                            break;
                        }
                        st.live_commands.drain(..).collect()
                    };
                    for cmd in cmds {
                        match cmd {
                            LiveCommand::SetCenterFreq(f) => {
                                cur_freq = f;
                                let _ = dev
                                    .configure_rx(
                                        cur_freq,
                                        active_cfg.sample_rate_hz,
                                        active_cfg.limesdr_gain_db,
                                        active_cfg.limesdr_lna_path,
                                    )
                                    .await;
                            }
                            LiveCommand::UpdateGains(s) => {
                                active_cfg = s;
                                let _ = dev
                                    .configure_rx(
                                        cur_freq,
                                        active_cfg.sample_rate_hz,
                                        active_cfg.limesdr_gain_db,
                                        active_cfg.limesdr_lna_path,
                                    )
                                    .await;
                            }
                        }
                    }
                    sleep_ms(20).await;
                }

                js_bridge::js_webusb_stop_bulk_stream(dev.dev_id);
                drop(on_usb_chunk);
                drop(on_usb_err);
                dev.stop_stream().await;
                webusb::io::close(dev_id).await;
                if let Some(e) = stream_err.borrow_mut().take() {
                    return Err(e);
                }
                Ok(())
            }

            _ => Err("Invalid WebUSB source".into()),
        }
    }

    pub async fn run_funcube_audio_session(
        shared: Rc<RefCell<SharedHardwareState>>,
        settings: SourceSettings,
        initial_freq_hz: u64,
        ctx: egui::Context,
    ) -> Result<(), String> {
        use webusb::funcube::{
            encode_fcd_freq_report, encode_fcd_u8_report, FCD_HID_CMD_SET_BIAS_TEE,
            FCD_HID_CMD_SET_IF_GAIN1, FCD_HID_CMD_SET_LNA_GAIN, FCD_HID_CMD_SET_MIXER_GAIN,
        };

        async fn apply_fcd_hid_settings(freq_hz: Option<u64>, s: &SourceSettings) {
            if let Some(f) = freq_hz {
                let _ = js_bridge::js_webhid_fcd_send(&encode_fcd_freq_report(f)).await;
            }
            let _ = js_bridge::js_webhid_fcd_send(&encode_fcd_u8_report(
                FCD_HID_CMD_SET_LNA_GAIN,
                u8::from(s.funcube_lna_enable),
            ))
            .await;
            let _ = js_bridge::js_webhid_fcd_send(&encode_fcd_u8_report(
                FCD_HID_CMD_SET_MIXER_GAIN,
                u8::from(s.funcube_mixer_enable),
            ))
            .await;
            let _ = js_bridge::js_webhid_fcd_send(&encode_fcd_u8_report(
                FCD_HID_CMD_SET_IF_GAIN1,
                s.funcube_if_gain_db.min(59),
            ))
            .await;
            let _ = js_bridge::js_webhid_fcd_send(&encode_fcd_u8_report(
                FCD_HID_CMD_SET_BIAS_TEE,
                u8::from(s.bias_tee),
            ))
            .await;
        }

        apply_fcd_hid_settings(Some(initial_freq_hz), &settings).await;

        let stream_params = Rc::new(RefCell::new((
            settings.funcube_swap_iq,
            10.0f32.powf(settings.funcube_software_gain_db / 20.0),
        )));
        let stream_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

        let shared_cb = shared.clone();
        let ctx_cb = ctx.clone();
        let params_cb = stream_params.clone();
        let on_chunk =
            Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
                let bytes = arr.to_vec();
                if !bytes.is_empty() {
                    let (swap_iq, gain_lin) = *params_cb.borrow();
                    let mut iq = Vec::new();
                    webusb::funcube::convert_stereo_f32_iq(&bytes, swap_iq, gain_lin, &mut iq);
                    if !iq.is_empty() {
                        shared_cb.borrow_mut().push_iq(iq, bytes.len());
                        ctx_cb.request_repaint();
                    }
                }
            });

        let err_cb = stream_err.clone();
        let shared_err = shared.clone();
        let ctx_err = ctx.clone();
        let on_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
            *err_cb.borrow_mut() = Some(msg);
            shared_err.borrow_mut().stop_flag = true;
            ctx_err.request_repaint();
        });

        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct StartedAudioInfo {
            sample_rate: u32,
            label: String,
        }

        let start_val = js_bridge::js_audio_iq_start(
            &settings.funcube_device_id,
            settings.sample_rate_hz,
            on_chunk.as_ref().unchecked_ref(),
            on_err.as_ref().unchecked_ref(),
        )
        .await
        .map_err(js_bridge::format_js_err)?;

        let info: StartedAudioInfo = start_val
            .as_string()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or(StartedAudioInfo {
                sample_rate: settings.sample_rate_hz,
                label: "USB Stereo Audio IQ".to_string(),
            });

        // Refresh enumerated audio device labels once microphone/audio-in permission is granted
        if let Ok(val) = js_bridge::js_audio_iq_list_inputs().await {
            if let Some(json) = val.as_string() {
                if let Ok(list) = serde_json::from_str::<Vec<super::AudioIqInputInfo>>(&json) {
                    shared.borrow_mut().audio_iq_inputs = list;
                }
            }
        }

        {
            let mut st = shared.borrow_mut();
            st.connecting = false;
            st.running = true;
            st.effective_sample_rate_hz = info.sample_rate.max(8_000);
            st.active_transport_label = format!("USB Audio IQ ({})", info.label);
            st.status_message = format!("Streaming {} ({} kS/s)", info.label, info.sample_rate / 1000);
        }
        ctx.request_repaint();

        loop {
            let cmds: Vec<LiveCommand> = {
                let mut st = shared.borrow_mut();
                if st.stop_flag {
                    break;
                }
                st.live_commands.drain(..).collect()
            };
            for cmd in cmds {
                match cmd {
                    LiveCommand::SetCenterFreq(f) => {
                        let _ = js_bridge::js_webhid_fcd_send(&encode_fcd_freq_report(f)).await;
                    }
                    LiveCommand::UpdateGains(s) => {
                        *stream_params.borrow_mut() = (
                            s.funcube_swap_iq,
                            10.0f32.powf(s.funcube_software_gain_db / 20.0),
                        );
                        apply_fcd_hid_settings(None, &s).await;
                    }
                }
            }
            sleep_ms(20).await;
        }

        js_bridge::js_audio_iq_stop();
        drop(on_chunk);
        drop(on_err);
        if let Some(e) = stream_err.borrow_mut().take() {
            return Err(e);
        }
        Ok(())
    }

    pub async fn run_network_session(
        shared: Rc<RefCell<SharedHardwareState>>,
        settings: SourceSettings,
        initial_freq_hz: u64,
        ctx: egui::Context,
    ) -> Result<(), String> {
        if settings.kind.sanitize() != SourceKind::WebSocketIq {
            return Err("Unsupported network source".into());
        }

        let ws_url = settings.ws_url.trim().to_string();
        let ws_format = settings.ws_format;
        let ws_json_control = settings.ws_json_control;

        let remote_closed_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let ws_parser = Rc::new(RefCell::new(network::WsIqStreamParser::default()));

        let shared_cb = shared.clone();
        let ctx_cb = ctx.clone();
        let remote_err_cb = remote_closed_err.clone();
        let parser_cb = ws_parser.clone();

        let on_chunk = Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
            let bytes = arr.to_vec();
            let raw_len = bytes.len();
            let mut iq = Vec::<Complex32>::new();
            let ev = parser_cb.borrow_mut().ingest(&bytes, ws_format, &mut iq);
            if let Some(ev) = ev {
                match ev {
                    network::WsStreamEvent::Error(msg) => {
                        *remote_err_cb.borrow_mut() = Some(msg);
                        shared_cb.borrow_mut().stop_flag = true;
                    }
                    network::WsStreamEvent::Info { rate_hz, message } => {
                        let mut st = shared_cb.borrow_mut();
                        if let Some(sr) = rate_hz {
                            st.effective_sample_rate_hz = sr;
                        }
                        if !message.is_empty() {
                            st.status_message = message;
                        }
                    }
                }
            }
            if !iq.is_empty() {
                shared_cb.borrow_mut().push_iq(iq, raw_len);
            }
            ctx_cb.request_repaint();
        });

        let closed_cb_ref = remote_closed_err.clone();
        let shared_close = shared.clone();
        let ctx_close = ctx.clone();
        let on_close = Closure::<dyn FnMut(String)>::new(move |reason: String| {
            let mut slot = closed_cb_ref.borrow_mut();
            if slot.is_none() {
                *slot = Some(reason);
            }
            shared_close.borrow_mut().stop_flag = true;
            ctx_close.request_repaint();
        });

        let target_space = settings.target_address_space();
        {
            let mut st = shared.borrow_mut();
            let cur_perm = st.perm_for_space(target_space);
            if st.origin_is_public
                && matches!(
                    cur_perm,
                    super::LocalNetworkPermState::Prompt | super::LocalNetworkPermState::Unknown
                )
            {
                st.status_message = "Allow Local Network Access in Chrome popup...".to_string();
                ctx.request_repaint();
            }
        }

        let conn_res = js_bridge::js_ws_connect(
            &ws_url,
            on_chunk.as_ref().unchecked_ref(),
            on_close.as_ref().unchecked_ref(),
        )
        .await;

        if let Ok(val) = js_bridge::js_lna_query_permissions().await {
            if let Some(json) = val.as_string() {
                if let Ok(snap) = serde_json::from_str::<network::LnaPermissionSnapshot>(&json) {
                    shared.borrow_mut().apply_lna_snapshot(&snap);
                }
            }
        }

        let conn_val = conn_res.map_err(js_bridge::format_js_err)?;
        let conn_json = conn_val.as_string().ok_or("Invalid socket info")?;
        let sock_info: network::ConnectedSocketInfo =
            serde_json::from_str(&conn_json).map_err(|e| e.to_string())?;
        let conn_id = sock_info.id;

        if ws_json_control {
            let open_msg = network::encode_ws_open_json(initial_freq_hz, settings.sample_rate_hz);
            let _ = js_bridge::js_ws_send_text(conn_id, &open_msg).await;
        }

        {
            let mut st = shared.borrow_mut();
            st.connecting = false;
            st.running = true;
            st.active_transport_label = sock_info.transport;
            st.status_message = format!("Streaming WebSocket IQ ({})", ws_format.label());
        }
        ctx.request_repaint();

        loop {
            let cmds: Vec<LiveCommand> = {
                let mut st = shared.borrow_mut();
                if st.stop_flag {
                    break;
                }
                st.live_commands.drain(..).collect()
            };

            if ws_json_control {
                for cmd in cmds {
                    if let LiveCommand::SetCenterFreq(f) = cmd {
                        let msg = network::encode_ws_tune_json(f);
                        let _ = js_bridge::js_ws_send_text(conn_id, &msg).await;
                    }
                }
            }

            sleep_ms(20).await;
        }

        js_bridge::js_net_close(conn_id);
        drop(on_chunk);
        drop(on_close);

        if let Some(err) = remote_closed_err.borrow_mut().take() {
            return Err(err);
        }
        Ok(())
    }

    async fn sleep_ms(ms: i32) {
        let p = js_sys::Promise::new(&mut |resolve, _| {
            if let Some(win) = web_sys::window() {
                let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(p).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockStorage(String);
    impl eframe::Storage for MockStorage {
        fn get_string(&self, _key: &str) -> Option<String> {
            Some(self.0.clone())
        }
        fn set_string(&mut self, _key: &str, _value: String) {}
        fn remove_string(&mut self, _key: &str) {}
        fn flush(&mut self) {}
    }

    #[test]
    fn legacy_removed_network_sources_migrate_cleanly_from_storage() {
        let storage = MockStorage(
            r#"(kind:UsrpUhdNet,sample_rate_hz:2000000,usrp_host:"192.168.5.10")"#.to_string(),
        );
        let mut parsed: SourceSettings =
            eframe::get_value(&storage, "source").expect("eframe storage migration");
        parsed.sanitize();
        assert_eq!(parsed.kind, SourceKind::RtlSdrUsb);
        assert_eq!(parsed.ws_url, network::DEFAULT_WS_IQ_URL);

        let legacy_json = r#"{"kind":"SpyServerNet","sample_rate_hz":2000000}"#;
        let mut parsed_json: SourceSettings =
            serde_json::from_str(legacy_json).expect("JSON migration");
        parsed_json.sanitize();
        assert_eq!(parsed_json.kind, SourceKind::RtlSdrUsb);
    }
}
