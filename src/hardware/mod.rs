pub mod js_bridge;
pub mod network;
pub mod webusb;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

use network::TransportPreference;
use webusb::UsbDeviceInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SourceKind {
    #[default]
    RtlSdrUsb,
    HackRfUsb,
    AirspyUsb,
    PlutoSdrUsb,
    UsrpUhdNet,
    RtlTcpNet,
    SpyServerNet,
    PlutoIiodNet,
    SoapyRemoteNet,
}

impl SourceKind {
    pub const ALL: [SourceKind; 9] = [
        SourceKind::RtlSdrUsb,
        SourceKind::HackRfUsb,
        SourceKind::AirspyUsb,
        SourceKind::PlutoSdrUsb,
        SourceKind::UsrpUhdNet,
        SourceKind::RtlTcpNet,
        SourceKind::SpyServerNet,
        SourceKind::PlutoIiodNet,
        SourceKind::SoapyRemoteNet,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SourceKind::RtlSdrUsb => "RTL-SDR (WebUSB)",
            SourceKind::HackRfUsb => "HackRF One (WebUSB)",
            SourceKind::AirspyUsb => "Airspy R2 / Mini (WebUSB)",
            SourceKind::PlutoSdrUsb => "ADALM-Pluto (WebUSB)",
            SourceKind::UsrpUhdNet => "USRP / UHD (Network)",
            SourceKind::RtlTcpNet => "RTL-TCP (Network)",
            SourceKind::SpyServerNet => "SpyServer (Network)",
            SourceKind::PlutoIiodNet => "ADALM-Pluto / libiio (Network)",
            SourceKind::SoapyRemoteNet => "SoapySDR Server (Network)",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            SourceKind::RtlSdrUsb => "USB: RTL-SDR",
            SourceKind::HackRfUsb => "USB: HackRF",
            SourceKind::AirspyUsb => "USB: Airspy",
            SourceKind::PlutoSdrUsb => "USB: PlutoSDR",
            SourceKind::UsrpUhdNet => "NET: USRP",
            SourceKind::RtlTcpNet => "NET: rtl_tcp",
            SourceKind::SpyServerNet => "NET: SpyServer",
            SourceKind::PlutoIiodNet => "NET: Pluto IIO",
            SourceKind::SoapyRemoteNet => "NET: SoapySDR",
        }
    }

    pub fn is_webusb(self) -> bool {
        matches!(
            self,
            SourceKind::RtlSdrUsb
                | SourceKind::HackRfUsb
                | SourceKind::AirspyUsb
                | SourceKind::PlutoSdrUsb
        )
    }

    pub fn usb_filters_json(self) -> &'static str {
        match self {
            SourceKind::RtlSdrUsb => webusb::rtlsdr::FILTERS_JSON,
            SourceKind::HackRfUsb => webusb::hackrf::FILTERS_JSON,
            SourceKind::AirspyUsb => webusb::airspy::FILTERS_JSON,
            SourceKind::PlutoSdrUsb => webusb::plutosdr::FILTERS_JSON,
            _ => "[]",
        }
    }

    pub fn matches_usb_device(self, dev: &UsbDeviceInfo) -> bool {
        match self {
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

fn default_usrp_host() -> String {
    network::usrp_uhd::DEFAULT_USRP_IP.to_string()
}

fn default_usrp_antenna() -> String {
    "RX2".to_string()
}

fn default_usrp_gain() -> f32 {
    45.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceSettings {
    pub kind: SourceKind,
    pub sample_rate_hz: u32,
    pub ppm_correction: i32,
    pub iq_invert: bool,
    pub bias_tee: bool,

    // RTL-SDR / rtl_tcp
    pub rtl_tuner_agc: bool,
    pub rtl_digital_agc: bool,
    pub rtl_gain_tenths_db: i32,
    pub rtl_direct_sampling: u8,
    pub rtl_offset_tuning: bool,

    // HackRF
    pub hackrf_lna_db: u8,
    pub hackrf_vga_db: u8,
    pub hackrf_amp_enable: bool,

    // Airspy
    pub airspy_lna_agc: bool,
    pub airspy_mixer_agc: bool,
    pub airspy_lna_gain: u8,
    pub airspy_mixer_gain: u8,
    pub airspy_vga_gain: u8,

    // PlutoSDR (WebUSB & iiod)
    pub pluto_agc: bool,
    pub pluto_gain_db: i32,

    // USRP / UHD (Ettus & ANTSDR)
    #[serde(default = "default_usrp_host")]
    pub usrp_host: String,
    #[serde(default)]
    pub usrp_args: String,
    #[serde(default = "default_usrp_antenna")]
    pub usrp_antenna: String,
    #[serde(default)]
    pub usrp_channel: usize,
    #[serde(default)]
    pub usrp_agc: bool,
    #[serde(default = "default_usrp_gain")]
    pub usrp_gain_db: f32,

    // Network endpoints
    pub transport: TransportPreference,
    pub rtl_tcp_host: String,
    pub rtl_tcp_port: u16,
    pub spyserver_host: String,
    pub spyserver_port: u16,
    pub spyserver_gain: u32,
    pub pluto_net_host: String,
    pub pluto_net_port: u16,
    pub soapy_host: String,
    pub soapy_port: u16,
    pub soapy_driver_args: String,
    pub soapy_agc: bool,
    pub soapy_gain_db: f32,
    pub ws_path: String,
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

            usrp_host: default_usrp_host(),
            usrp_args: String::new(),
            usrp_antenna: default_usrp_antenna(),
            usrp_channel: 0,
            usrp_agc: false,
            usrp_gain_db: default_usrp_gain(),

            transport: TransportPreference::Auto,
            rtl_tcp_host: "127.0.0.1".to_string(),
            rtl_tcp_port: network::rtl_tcp::DEFAULT_PORT,
            spyserver_host: "127.0.0.1".to_string(),
            spyserver_port: network::spyserver::DEFAULT_PORT,
            spyserver_gain: 14,
            pluto_net_host: "192.168.2.1".to_string(),
            pluto_net_port: network::iiod::DEFAULT_PORT,
            soapy_host: "127.0.0.1".to_string(),
            soapy_port: network::soapy_remote::DEFAULT_PORT,
            soapy_driver_args: "".to_string(),
            soapy_agc: true,
            soapy_gain_db: 30.0,
            ws_path: "".to_string(),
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
        ctrl
    }

    pub fn is_running(&self) -> bool {
        let st = self.shared.borrow();
        st.running || st.connecting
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
        let t0 = web_time::Instant::now();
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
                // Detect embedded webview auto-cancelled WebUSB chooser (< 80 ms rejection without showing UI) on local loopback server
                if kind == SourceKind::RtlSdrUsb
                    && js_bridge::js_is_loopback_host()
                    && t0.elapsed().as_millis() < 80
                    && (err.contains("No device selected") || err.contains("NotFoundError"))
                {
                    Err("__EMBEDDED_WEBVIEW_RTL_FALLBACK__".to_string())
                } else if err.contains("No device selected") || err.contains("NotFoundError") {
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
        let dev_id = match resolve_usb_device_id(&shared, settings.kind).await {
            Ok(id) => id,
            Err(e) if e == "__EMBEDDED_WEBVIEW_RTL_FALLBACK__" => {
                log::info!(
                    "[TekkSDR] Embedded webview auto-cancelled WebUSB chooser; falling back to local /ws/rtlsdr bridge"
                );
                return run_local_rtlsdr_ws_fallback(shared, settings, initial_freq_hz, ctx).await;
            }
            Err(e) => return Err(e),
        };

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

    async fn run_local_rtlsdr_ws_fallback(
        shared: Rc<RefCell<SharedHardwareState>>,
        settings: SourceSettings,
        initial_freq_hz: u64,
        ctx: egui::Context,
    ) -> Result<(), String> {
        let remote_closed_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let rtl_parser = Rc::new(RefCell::new(network::rtl_tcp::RtlTcpStreamParser::default()));
        let shared_cb = shared.clone();
        let ctx_cb = ctx.clone();
        let rtl_p_cb = rtl_parser.clone();

        let on_chunk = Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
            let bytes = arr.to_vec();
            let raw_len = bytes.len();
            let mut iq = Vec::<Complex32>::new();
            let mut parser = rtl_p_cb.borrow_mut();
            parser.ingest(&bytes, &mut iq);
            let mut st = shared_cb.borrow_mut();
            if let Some((tuner, _)) = parser.detected_tuner {
                st.status_message = format!("Streaming RTL-SDR ({tuner})");
            }
            st.push_iq(iq, raw_len);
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

        let conn_val = js_bridge::js_net_connect(
            "rtlsdr_ws",
            "127.0.0.1",
            0,
            "",
            on_chunk.as_ref().unchecked_ref(),
            on_close.as_ref().unchecked_ref(),
        )
        .await
        .map_err(js_bridge::format_js_err)?;

        let conn_json = conn_val.as_string().ok_or("Invalid socket info")?;
        let sock_info: network::ConnectedSocketInfo =
            serde_json::from_str(&conn_json).map_err(|e| e.to_string())?;
        let conn_id = sock_info.id;

        let setup = network::rtl_tcp::encode_initial_setup(
            initial_freq_hz,
            settings.sample_rate_hz,
            settings.rtl_tuner_agc,
            settings.rtl_digital_agc,
            settings.rtl_gain_tenths_db,
            settings.ppm_correction,
            settings.rtl_direct_sampling,
            settings.rtl_offset_tuning,
            settings.bias_tee,
        );
        js_bridge::js_net_send(conn_id, &setup)
            .await
            .map_err(js_bridge::format_js_err)?;

        {
            let mut st = shared.borrow_mut();
            st.connecting = false;
            st.running = true;
            st.active_transport_label = sock_info.transport;
            st.status_message = "Streaming RTL-SDR (USB)".to_string();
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
                let mut pkt = Vec::new();
                match cmd {
                    LiveCommand::SetCenterFreq(f) => {
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_FREQ,
                            f as u32,
                        ));
                    }
                    LiveCommand::UpdateGains(s) => {
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_FREQ_CORRECTION,
                            s.ppm_correction as u32,
                        ));
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_AGC_MODE,
                            if s.rtl_digital_agc { 1 } else { 0 },
                        ));
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_GAIN_MODE,
                            if s.rtl_tuner_agc { 0 } else { 1 },
                        ));
                        if !s.rtl_tuner_agc {
                            pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                                network::rtl_tcp::CMD_SET_GAIN,
                                s.rtl_gain_tenths_db.max(0) as u32,
                            ));
                        }
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_BIAS_TEE,
                            if s.bias_tee { 1 } else { 0 },
                        ));
                    }
                }
                if !pkt.is_empty() {
                    let _ = js_bridge::js_net_send(conn_id, &pkt).await;
                }
            }
            sleep_ms(20).await;
        }

        js_bridge::js_net_close(conn_id);
        drop(on_chunk);
        drop(on_close);
        if let Some(e) = remote_closed_err.borrow_mut().take() {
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
        let (js_mode, host, port) = match settings.kind {
            SourceKind::UsrpUhdNet => ("usrp_ws", settings.usrp_host.clone(), 0u16),
            SourceKind::RtlTcpNet => (
                settings.transport.js_mode(),
                settings.rtl_tcp_host.clone(),
                settings.rtl_tcp_port,
            ),
            SourceKind::SpyServerNet => (
                settings.transport.js_mode(),
                settings.spyserver_host.clone(),
                settings.spyserver_port,
            ),
            SourceKind::PlutoIiodNet => (
                settings.transport.js_mode(),
                settings.pluto_net_host.clone(),
                settings.pluto_net_port,
            ),
            SourceKind::SoapyRemoteNet => (
                settings.transport.js_mode(),
                settings.soapy_host.clone(),
                settings.soapy_port,
            ),
            _ => return Err("Invalid network source".into()),
        };

        let remote_closed_err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let conn_id_cell: Rc<RefCell<Option<u32>>> = Rc::new(RefCell::new(None));

        let rtl_parser = Rc::new(RefCell::new(network::rtl_tcp::RtlTcpStreamParser::default()));
        let spy_parser = Rc::new(RefCell::new(network::spyserver::SpyServerParser::default()));
        let spy_dev_info: Rc<RefCell<Option<network::spyserver::SpyServerDeviceInfo>>> =
            Rc::new(RefCell::new(None));
        let (iiod_init_bytes, iiod_init_acks) = network::iiod::build_initial_iiod_batch(
            initial_freq_hz,
            settings.sample_rate_hz,
            settings.pluto_agc,
            settings.pluto_gain_db,
        );
        let iiod_parser = Rc::new(RefCell::new(network::iiod::IiodStreamParser::new(
            iiod_init_acks,
        )));
        let soapy_parser =
            Rc::new(RefCell::new(network::soapy_remote::SoapyStreamParser::default()));

        let kind = settings.kind;
        let target_sr = settings.sample_rate_hz;
        let spy_gain_init = settings.spyserver_gain;
        let shared_cb = shared.clone();
        let ctx_cb = ctx.clone();
        let conn_id_cb = conn_id_cell.clone();
        let remote_err_cb = remote_closed_err.clone();
        let rtl_p_cb = rtl_parser.clone();
        let spy_p_cb = spy_parser.clone();
        let spy_info_cb = spy_dev_info.clone();
        let iiod_p_cb = iiod_parser.clone();
        let soapy_p_cb = soapy_parser.clone();

        let on_chunk = Closure::<dyn FnMut(js_sys::Uint8Array)>::new(move |arr: js_sys::Uint8Array| {
            let bytes = arr.to_vec();
            let raw_len = bytes.len();
            match kind {
                SourceKind::UsrpUhdNet => {
                    if let Some(frame) = network::usrp_uhd::parse_usrp_ws_frame(&bytes) {
                        match frame {
                            network::usrp_uhd::UsrpFrame::Event(ev) => {
                                if ev.event_type == "error" {
                                    log::error!("[USRP UHD] {}", ev.message);
                                    *remote_err_cb.borrow_mut() = Some(ev.message);
                                    shared_cb.borrow_mut().stop_flag = true;
                                } else {
                                    log::info!(
                                        "[USRP UHD] {} (rate={} Hz): {}",
                                        ev.device,
                                        ev.rate,
                                        ev.message
                                    );
                                    let mut st = shared_cb.borrow_mut();
                                    if ev.rate > 0 {
                                        st.effective_sample_rate_hz = ev.rate;
                                    }
                                    if !ev.message.is_empty() {
                                        st.status_message = ev.message;
                                    } else if !ev.device.is_empty() {
                                        st.status_message = format!("USRP: {}", ev.device);
                                    }
                                }
                            }
                            network::usrp_uhd::UsrpFrame::Iq(iq) => {
                                shared_cb.borrow_mut().push_iq(iq, raw_len);
                            }
                        }
                    }
                }
                SourceKind::RtlTcpNet => {
                    let mut iq = Vec::<Complex32>::new();
                    let mut parser = rtl_p_cb.borrow_mut();
                    parser.ingest(&bytes, &mut iq);
                    let mut st = shared_cb.borrow_mut();
                    if let Some((tuner, _)) = parser.detected_tuner {
                        st.status_message = format!("rtl_tcp connected ({tuner})");
                    }
                    st.push_iq(iq, raw_len);
                }
                SourceKind::SpyServerNet => {
                    let events = spy_p_cb.borrow_mut().ingest(&bytes);
                    for ev in events {
                        match ev {
                            network::spyserver::SpyServerEvent::DeviceInfo(info) => {
                                let (stage, eff_sr) = info.best_decimation_for_rate(target_sr);
                                let forced_fmt = info.forced_iq_format;
                                let name = info.device_name();
                                *spy_info_cb.borrow_mut() = Some(info);
                                {
                                    let mut st = shared_cb.borrow_mut();
                                    st.effective_sample_rate_hz = eff_sr;
                                    st.status_message = format!("SpyServer: {name}");
                                }
                                if let Some(cid) = *conn_id_cb.borrow() {
                                    let cfg_bytes = network::spyserver::encode_stream_config(
                                        initial_freq_hz,
                                        stage,
                                        spy_gain_init,
                                        forced_fmt,
                                    );
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let _ = js_bridge::js_net_send(cid, &cfg_bytes).await;
                                    });
                                }
                            }
                            network::spyserver::SpyServerEvent::ClientSync {
                                can_control, ..
                            } => {
                                shared_cb.borrow_mut().status_message = if can_control {
                                    "SpyServer streaming (Full Control)".into()
                                } else {
                                    "SpyServer streaming (Shared Read-Only)".into()
                                };
                            }
                            network::spyserver::SpyServerEvent::IqSamples(iq) => {
                                shared_cb.borrow_mut().push_iq(iq, raw_len);
                            }
                        }
                    }
                }
                SourceKind::PlutoIiodNet => {
                    let (chunks, need_next) = iiod_p_cb.borrow_mut().ingest(&bytes);
                    {
                        let mut st = shared_cb.borrow_mut();
                        for iq in chunks {
                            st.push_iq(iq, raw_len);
                        }
                    }
                    if need_next {
                        if let Some(cid) = *conn_id_cb.borrow() {
                            let req = network::iiod::build_readbuf_cmd();
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = js_bridge::js_net_send(cid, &req).await;
                            });
                        }
                    }
                }
                SourceKind::SoapyRemoteNet => {
                    let mut iq = Vec::<Complex32>::new();
                    soapy_p_cb.borrow_mut().ingest(&bytes, &mut iq);
                    shared_cb.borrow_mut().push_iq(iq, raw_len);
                }
                _ => {}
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

        let conn_val = js_bridge::js_net_connect(
            js_mode,
            &host,
            port,
            &settings.ws_path,
            on_chunk.as_ref().unchecked_ref(),
            on_close.as_ref().unchecked_ref(),
        )
        .await
        .map_err(js_bridge::format_js_err)?;

        let conn_json = conn_val.as_string().ok_or("Invalid socket info")?;
        let sock_info: network::ConnectedSocketInfo =
            serde_json::from_str(&conn_json).map_err(|e| e.to_string())?;
        let conn_id = sock_info.id;
        *conn_id_cell.borrow_mut() = Some(conn_id);

        let handshake = match settings.kind {
            SourceKind::UsrpUhdNet => network::usrp_uhd::encode_open(
                &settings.usrp_host,
                &settings.usrp_args,
                initial_freq_hz,
                settings.sample_rate_hz,
                settings.usrp_gain_db,
                settings.usrp_agc,
                &settings.usrp_antenna,
                settings.usrp_channel,
            ),
            SourceKind::RtlTcpNet => network::rtl_tcp::encode_initial_setup(
                initial_freq_hz,
                settings.sample_rate_hz,
                settings.rtl_tuner_agc,
                settings.rtl_digital_agc,
                settings.rtl_gain_tenths_db,
                settings.ppm_correction,
                settings.rtl_direct_sampling,
                settings.rtl_offset_tuning,
                settings.bias_tee,
            ),
            SourceKind::SpyServerNet => network::spyserver::encode_hello("TekkSDR"),
            SourceKind::PlutoIiodNet => iiod_init_bytes,
            SourceKind::SoapyRemoteNet => network::soapy_remote::encode_handshake_and_start(
                &settings.soapy_driver_args,
                initial_freq_hz,
                settings.sample_rate_hz,
                settings.soapy_agc,
                settings.soapy_gain_db as f64,
            ),
            _ => Vec::new(),
        };

        if !handshake.is_empty() {
            js_bridge::js_net_send(conn_id, &handshake)
                .await
                .map_err(js_bridge::format_js_err)?;
        }

        {
            let mut st = shared.borrow_mut();
            st.connecting = false;
            st.running = true;
            st.active_transport_label = sock_info.transport;
            st.status_message = if settings.kind == SourceKind::UsrpUhdNet {
                format!("Opening USRP {}...", settings.usrp_host)
            } else {
                format!("Connected to {host}:{port}")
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
                let mut pkt = Vec::new();
                match (settings.kind, cmd) {
                    (SourceKind::UsrpUhdNet, LiveCommand::SetCenterFreq(f)) => {
                        pkt.extend_from_slice(&network::usrp_uhd::encode_tune(f));
                    }
                    (SourceKind::UsrpUhdNet, LiveCommand::UpdateGains(s)) => {
                        pkt.extend_from_slice(&network::usrp_uhd::encode_gain(
                            s.usrp_gain_db,
                            s.usrp_agc,
                            &s.usrp_antenna,
                        ));
                    }
                    (SourceKind::RtlTcpNet, LiveCommand::SetCenterFreq(f)) => {
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_FREQ,
                            f as u32,
                        ));
                    }
                    (SourceKind::RtlTcpNet, LiveCommand::UpdateGains(s)) => {
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_FREQ_CORRECTION,
                            s.ppm_correction as u32,
                        ));
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_AGC_MODE,
                            if s.rtl_digital_agc { 1 } else { 0 },
                        ));
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_GAIN_MODE,
                            if s.rtl_tuner_agc { 0 } else { 1 },
                        ));
                        if !s.rtl_tuner_agc {
                            pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                                network::rtl_tcp::CMD_SET_GAIN,
                                s.rtl_gain_tenths_db.max(0) as u32,
                            ));
                        }
                        pkt.extend_from_slice(&network::rtl_tcp::encode_command(
                            network::rtl_tcp::CMD_SET_BIAS_TEE,
                            if s.bias_tee { 1 } else { 0 },
                        ));
                    }
                    (SourceKind::SpyServerNet, LiveCommand::SetCenterFreq(f)) => {
                        pkt.extend_from_slice(&network::spyserver::encode_setting(
                            network::spyserver::SETTING_IQ_FREQUENCY,
                            f as u32,
                        ));
                    }
                    (SourceKind::SpyServerNet, LiveCommand::UpdateGains(s)) => {
                        pkt.extend_from_slice(&network::spyserver::encode_setting(
                            network::spyserver::SETTING_GAIN,
                            s.spyserver_gain,
                        ));
                        if let Some(info) = spy_dev_info.borrow().as_ref() {
                            let (stage, eff_sr) = info.best_decimation_for_rate(s.sample_rate_hz);
                            shared.borrow_mut().effective_sample_rate_hz = eff_sr;
                            pkt.extend_from_slice(&network::spyserver::encode_setting(
                                network::spyserver::SETTING_IQ_DECIMATION,
                                stage,
                            ));
                        }
                    }
                    (SourceKind::PlutoIiodNet, LiveCommand::SetCenterFreq(f)) => {
                        iiod_parser.borrow_mut().pending_cmd_acks += 1;
                        pkt.extend_from_slice(&webusb::plutosdr::build_iiod_writeattr(
                            "ad9361-phy",
                            "OUTPUT altvoltage0",
                            "frequency",
                            &f.clamp(70_000_000, 6_000_000_000).to_string(),
                        ));
                    }
                    (SourceKind::PlutoIiodNet, LiveCommand::UpdateGains(s)) => {
                        let mode = if s.pluto_agc { "slow_attack" } else { "manual" };
                        let mut acks = 1;
                        pkt.extend_from_slice(&webusb::plutosdr::build_iiod_writeattr(
                            "ad9361-phy",
                            "INPUT voltage0",
                            "gain_control_mode",
                            mode,
                        ));
                        if !s.pluto_agc {
                            acks += 1;
                            pkt.extend_from_slice(&webusb::plutosdr::build_iiod_writeattr(
                                "ad9361-phy",
                                "INPUT voltage0",
                                "hardwaregain",
                                &s.pluto_gain_db.clamp(-3, 71).to_string(),
                            ));
                        }
                        iiod_parser.borrow_mut().pending_cmd_acks += acks;
                    }
                    (SourceKind::SoapyRemoteNet, LiveCommand::SetCenterFreq(f)) => {
                        pkt.extend_from_slice(&network::soapy_remote::encode_set_frequency(f));
                    }
                    (SourceKind::SoapyRemoteNet, LiveCommand::UpdateGains(s)) => {
                        pkt.extend_from_slice(&network::soapy_remote::encode_set_gain(
                            s.soapy_agc,
                            s.soapy_gain_db as f64,
                        ));
                    }
                    _ => {}
                }

                if !pkt.is_empty() {
                    let _ = js_bridge::js_net_send(conn_id, &pkt).await;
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
