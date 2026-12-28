pub mod js_bridge;
pub mod network;
pub mod webusb;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

use network::{AddressSpaceKind, LocalNetworkPermState, WsIqFormat};
use webusb::UsbDeviceInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SourceKind {
    #[default]
    RtlSdrUsb,
    HackRfUsb,
    AirspyUsb,
    PlutoSdrUsb,
    WebSocketIq,
    #[serde(other)]
    LegacyRemoved,
}

impl SourceKind {
    pub const ALL: [SourceKind; 5] = [
        SourceKind::RtlSdrUsb,
        SourceKind::HackRfUsb,
        SourceKind::AirspyUsb,
        SourceKind::PlutoSdrUsb,
        SourceKind::WebSocketIq,
    ];

    pub fn sanitize(self) -> Self {
        match self {
            SourceKind::LegacyRemoved => SourceKind::RtlSdrUsb,
            other => other,
        }
    }

    pub fn label(self) -> &'static str {
        match self.sanitize() {
            SourceKind::RtlSdrUsb => "RTL-SDR (WebUSB)",
            SourceKind::HackRfUsb => "HackRF One (WebUSB)",
            SourceKind::AirspyUsb => "Airspy R2 / Mini (WebUSB)",
            SourceKind::PlutoSdrUsb => "ADALM-Pluto (WebUSB)",
            SourceKind::WebSocketIq => "WebSocket IQ (ws:// / wss://)",
            SourceKind::LegacyRemoved => "RTL-SDR (WebUSB)",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self.sanitize() {
            SourceKind::RtlSdrUsb => "USB: RTL-SDR",
            SourceKind::HackRfUsb => "USB: HackRF",
            SourceKind::AirspyUsb => "USB: Airspy",
            SourceKind::PlutoSdrUsb => "USB: PlutoSDR",
            SourceKind::WebSocketIq => "NET: WebSocket",
            SourceKind::LegacyRemoved => "USB: RTL-SDR",
        }
    }

    pub fn is_webusb(self) -> bool {
        matches!(
            self.sanitize(),
            SourceKind::RtlSdrUsb
                | SourceKind::HackRfUsb
                | SourceKind::AirspyUsb
                | SourceKind::PlutoSdrUsb
        )
    }

    pub fn usb_filters_json(self) -> &'static str {
        match self.sanitize() {
            SourceKind::RtlSdrUsb => webusb::rtlsdr::FILTERS_JSON,
            SourceKind::HackRfUsb => webusb::hackrf::FILTERS_JSON,
            SourceKind::AirspyUsb => webusb::airspy::FILTERS_JSON,
            SourceKind::PlutoSdrUsb => webusb::plutosdr::FILTERS_JSON,
            _ => "[]",
        }
    }

    pub fn matches_usb_device(self, dev: &UsbDeviceInfo) -> bool {
        match self.sanitize() {
            SourceKind::RtlSdrUsb => webusb::rtlsdr::matches_vid_pid(dev.vendor_id, dev.product_id),
            SourceKind::HackRfUsb => webusb::hackrf::matches_vid_pid(dev.vendor_id, dev.product_id),
            SourceKind::AirspyUsb => webusb::airspy::matches_vid_pid(dev.vendor_id, dev.product_id),
            SourceKind::PlutoSdrUsb => {
                webusb::plutosdr::matches_vid_pid(dev.vendor_id, dev.product_id)
            }
            _ => false,
        }
    }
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
        ctrl.refresh_lna_permissions();
        ctrl
    }

    pub fn is_running(&self) -> bool {
        let st = self.shared.borrow();
        st.running || st.connecting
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
                    let mut st = shared.borrow_mut();
                    if st.selected_usb_id.is_none() {
                        st.selected_usb_id = list.first().map(|d| d.id);
                    }
                    st.paired_usb_devices = list;
                }
            });
        }
    }

    pub fn pair_usb_device(&self, kind: SourceKind) {
        #[cfg(target_arch = "wasm32")]
        {
            let shared = self.shared.clone();
            let filters = kind.usb_filters_json();
            wasm_bindgen_futures::spawn_local(async move {
                match webusb::io::request_device(filters).await {
                    Ok(dev) => {
                        let mut st = shared.borrow_mut();
                        st.last_error = None;
                        st.status_message = format!("Paired {}", dev.display_label());
                        st.selected_usb_id = Some(dev.id);
                        if !st.paired_usb_devices.iter().any(|d| d.id == dev.id) {
                            st.paired_usb_devices.push(dev);
                        }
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
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = kind;
        }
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
                st.selected_usb_id = st
                    .paired_usb_devices
                    .iter()
                    .find(|d| kind.matches_usb_device(d))
                    .or_else(|| st.paired_usb_devices.first())
                    .map(|d| d.id);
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
        {
            let mut st = self.shared.borrow_mut();
            if st.running || st.connecting {
                return;
            }
            st.stop_flag = false;
            st.connecting = true;
            st.last_error = None;
            st.effective_sample_rate_hz = settings.sample_rate_hz;
            st.iq_chunks.clear();
            st.live_commands.clear();
            st.status_message = format!("Connecting to {}...", settings.kind.label());
        }

        #[cfg(target_arch = "wasm32")]
        {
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

                let mut st = shared.borrow_mut();
                st.running = false;
                st.connecting = false;
                st.active_transport_label = "Idle".to_string();
                if let Err(err) = res {
                    log::error!("[TekkSDR] Stream ended with error: {err}");
                    st.status_message = "Error".to_string();
                    st.last_error = Some(err);
                } else {
                    log::info!("[TekkSDR] Stream stopped cleanly.");
                    st.status_message = "Stopped".to_string();
                }
                ctx.request_repaint();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (center_freq_hz, ctx);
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

    async fn resolve_usb_device_id(
        shared: &Rc<RefCell<SharedHardwareState>>,
        kind: SourceKind,
    ) -> Result<u32, String> {
        // Refresh already-granted WebUSB devices first so previously paired dongles work immediately
        if let Ok(list) = webusb::io::list_paired().await {
            let mut st = shared.borrow_mut();
            for d in list {
                if !st.paired_usb_devices.iter().any(|x| x.id == d.id) {
                    st.paired_usb_devices.push(d);
                }
            }
        }
        {
            let st = shared.borrow();
            if let Some(sel) = st.selected_usb_id {
                if st
                    .paired_usb_devices
                    .iter()
                    .any(|d| d.id == sel && kind.matches_usb_device(d))
                {
                    return Ok(sel);
                }
            }
            if let Some(matching) = st
                .paired_usb_devices
                .iter()
                .find(|d| kind.matches_usb_device(d))
            {
                return Ok(matching.id);
            }
        }
        match webusb::io::request_device(kind.usb_filters_json()).await {
            Ok(dev) => {
                let id = dev.id;
                let mut st = shared.borrow_mut();
                st.selected_usb_id = Some(id);
                if !st.paired_usb_devices.iter().any(|d| d.id == id) {
                    st.paired_usb_devices.push(dev);
                }
                Ok(id)
            }
            Err(err) => {
                if err.contains("No device selected") || err.contains("NotFoundError") {
                    Err("No WebUSB SDR selected. Plug in your USB SDR and click 'Pair USB SDR'.".to_string())
                } else {
                    Err(err)
                }
            }
        }
    }

    pub async fn run_webusb_session(
        shared: Rc<RefCell<SharedHardwareState>>,
        settings: SourceSettings,
        initial_freq_hz: u64,
        ctx: egui::Context,
    ) -> Result<(), String> {
        let dev_id = resolve_usb_device_id(&shared, settings.kind).await?;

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

                let mut iq_buf = Vec::new();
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

                    let bytes = webusb::io::bulk_in(dev.dev_id, dev.bulk_in_ep, 131_072).await?;
                    if !bytes.is_empty() {
                        webusb::hackrf::convert_i8_iq(&bytes, &mut iq_buf);
                        shared
                            .borrow_mut()
                            .push_iq(std::mem::take(&mut iq_buf), bytes.len());
                        ctx.request_repaint();
                    }
                }
                let _ = dev.set_rx_mode(false).await;
                let _ = dev.set_bias_tee(false).await;
                webusb::io::close(dev_id).await;
                Ok(())
            }

            SourceKind::AirspyUsb => {
                let dev = webusb::airspy::driver::AirspyUsb::open(dev_id).await?;
                let actual_sr = dev.set_sample_rate(settings.sample_rate_hz).await?;
                dev.set_center_freq(initial_freq_hz).await?;
                dev.set_gains(
                    settings.airspy_lna_agc,
                    settings.airspy_mixer_agc,
                    settings.airspy_lna_gain,
                    settings.airspy_mixer_gain,
                    settings.airspy_vga_gain,
                )
                .await?;
                dev.set_bias_tee(settings.bias_tee).await?;
                dev.set_rx_mode(true).await?;

                {
                    let mut st = shared.borrow_mut();
                    st.connecting = false;
                    st.running = true;
                    st.effective_sample_rate_hz = actual_sr;
                    st.active_transport_label = "WebUSB Bulk (Airspy Fs/4 DDC)".to_string();
                    st.status_message = "Streaming Airspy via WebUSB".to_string();
                }

                let mut ddc = webusb::airspy::AirspyHalfbandDdc::default();
                let mut iq_buf = Vec::new();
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

                    let bytes = webusb::io::bulk_in(dev.dev_id, dev.bulk_in_ep, 131_072).await?;
                    if !bytes.is_empty() {
                        ddc.process_u16_le_bytes(&bytes, &mut iq_buf);
                        shared
                            .borrow_mut()
                            .push_iq(std::mem::take(&mut iq_buf), bytes.len());
                        ctx.request_repaint();
                    }
                }
                let _ = dev.set_rx_mode(false).await;
                let _ = dev.set_bias_tee(false).await;
                webusb::io::close(dev_id).await;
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

            _ => Err("Invalid WebUSB source".into()),
        }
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
