pub mod app;
pub mod audio;
pub mod colormaps;
pub mod dsp;
pub mod freq_manager;
pub mod geo_presets;
pub mod hardware;
pub mod recorder;
pub mod theme;
pub mod ui;

pub use app::TekkSdrApp;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
#[wasm_bindgen]
pub struct WebHandle {
    runner: eframe::WebRunner,
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
impl WebHandle {
    #[allow(clippy::new_without_default)]
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        console_error_panic_hook::set_once();
        eframe::WebLogger::init(log::LevelFilter::Info).ok();
        Self {
            runner: eframe::WebRunner::new(),
        }
    }

    #[wasm_bindgen]
    pub async fn start(&self, canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
        let web_options = eframe::WebOptions::default();
        self.runner
            .start(
                canvas,
                web_options,
                Box::new(|cc| Ok(Box::new(TekkSdrApp::new(cc)))),
            )
            .await
    }

    #[wasm_bindgen]
    pub fn destroy(&self) {
        self.runner.destroy();
    }

    #[wasm_bindgen]
    pub fn has_panicked(&self) -> bool {
        self.runner.has_panicked()
    }

    #[wasm_bindgen]
    pub fn telemetry_json(&self) -> String {
        app::read_latest_telemetry_json()
    }

    #[wasm_bindgen]
    pub fn select_source(&self, source_key: &str) {
        use hardware::SourceKind;
        let kind = match source_key {
            "rtlsdr_usb" => Some(SourceKind::RtlSdrUsb),
            "hackrf_usb" => Some(SourceKind::HackRfUsb),
            "airspy_usb" => Some(SourceKind::AirspyUsb),
            "pluto_usb" => Some(SourceKind::PlutoSdrUsb),
            "usrp_net" => Some(SourceKind::UsrpUhdNet),
            "rtl_tcp" => Some(SourceKind::RtlTcpNet),
            "spyserver" => Some(SourceKind::SpyServerNet),
            "pluto_net" => Some(SourceKind::PlutoIiodNet),
            "soapy_net" => Some(SourceKind::SoapyRemoteNet),
            _ => None,
        };
        if let Some(k) = kind {
            app::enqueue_external_cmd(app::ExternalControlCmd::SelectSource(k));
        }
    }

    #[wasm_bindgen]
    pub fn set_usrp_host(&self, host: &str) {
        app::enqueue_external_cmd(app::ExternalControlCmd::SetUsrpHost(host.to_string()));
    }

    #[wasm_bindgen]
    pub fn tune_vfo(&self, freq_hz: f64) {
        app::enqueue_external_cmd(app::ExternalControlCmd::TuneVfo(freq_hz.round() as u64));
    }

    #[wasm_bindgen]
    pub fn start_stream(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::Start);
    }

    #[wasm_bindgen]
    pub fn stop_stream(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::Stop);
    }
}
