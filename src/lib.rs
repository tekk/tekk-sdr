pub mod app;
pub mod audio;
#[cfg(target_arch = "wasm32")]
pub mod canvas2d_runner;
#[cfg(target_arch = "wasm32")]
pub mod canvas_glyphs;
pub mod colormaps;
pub mod debug_log;
pub mod dsp;
pub mod freq_manager;
pub mod geo_presets;
pub mod hardware;
pub mod recorder;
pub mod sw_rasterizer;
pub mod theme;
pub mod ui;

pub use app::TekkSdrApp;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
#[wasm_bindgen]
pub struct WebHandle {
    runner: eframe::WebRunner,
    canvas2d: canvas2d_runner::Canvas2dRunner,
    using_canvas2d: Rc<RefCell<bool>>,
}

#[cfg(target_arch = "wasm32")]
fn query_forces_canvas2d() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .map(|s| {
            s.contains("renderer=canvas2d")
                || s.contains("renderer=software")
                || s.contains("webgl=0")
        })
        .unwrap_or(false)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
impl WebHandle {
    #[allow(clippy::new_without_default)]
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        console_error_panic_hook::set_once();
        debug_log::init_logger();
        Self {
            runner: eframe::WebRunner::new(),
            canvas2d: canvas2d_runner::Canvas2dRunner::new(),
            using_canvas2d: Rc::new(RefCell::new(false)),
        }
    }

    #[wasm_bindgen]
    pub async fn start(&self, canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
        if query_forces_canvas2d() {
            log::info!("[TekkSDR] URL requested Canvas 2D software renderer.");
            app::set_active_renderer_label("canvas2d");
            *self.using_canvas2d.borrow_mut() = true;
            return self.canvas2d.start(canvas);
        }

        let web_options = eframe::WebOptions::default();
        match self
            .runner
            .start(
                canvas.clone(),
                web_options,
                Box::new(|cc| {
                    cc.egui_ctx.add_glyph_rasterizer(
                        crate::canvas_glyphs::browser_glyph_rasterizer(),
                    );
                    Ok(Box::new(TekkSdrApp::new(cc)))
                }),
            )
            .await
        {
            Ok(()) => {
                app::set_active_renderer_label("webgl");
                *self.using_canvas2d.borrow_mut() = false;
                Ok(())
            }
            Err(webgl_err) => {
                let err_msg = webgl_err
                    .as_string()
                    .unwrap_or_else(|| format!("{webgl_err:?}"));
                if err_msg.contains("Using exceptions for control flow") {
                    app::set_active_renderer_label("webgl");
                    *self.using_canvas2d.borrow_mut() = false;
                    return Ok(());
                }
                log::warn!(
                    "[TekkSDR] WebGL initialization unavailable ({err_msg}); automatically falling back to Canvas 2D software renderer."
                );
                app::set_active_renderer_label("canvas2d");
                *self.using_canvas2d.borrow_mut() = true;
                self.canvas2d.start(canvas)
            }
        }
    }

    #[wasm_bindgen]
    pub fn renderer_backend(&self) -> String {
        app::get_active_renderer_label()
    }

    #[wasm_bindgen]
    pub fn destroy(&self) {
        if *self.using_canvas2d.borrow() {
            self.canvas2d.destroy();
        } else {
            self.runner.destroy();
        }
    }

    #[wasm_bindgen]
    pub fn has_panicked(&self) -> bool {
        if *self.using_canvas2d.borrow() {
            false
        } else {
            self.runner.has_panicked()
        }
    }

    #[wasm_bindgen]
    pub fn telemetry_json(&self) -> String {
        app::read_latest_telemetry_json()
    }

    #[wasm_bindgen]
    pub fn debug_log_text(&self) -> String {
        debug_log::format_plain_text(debug_log::DebugLevel::Debug, "")
    }

    #[wasm_bindgen]
    pub fn debug_log_json(&self) -> String {
        debug_log::entries_json()
    }

    #[wasm_bindgen]
    pub fn diagnostic_report(&self) -> String {
        debug_log::build_diagnostic_report(
            &app::read_latest_telemetry_json(),
            &hardware::js_bridge::js_env_summary(),
            debug_log::DebugLevel::Debug,
            "",
        )
    }

    #[wasm_bindgen]
    pub fn clear_debug_log(&self) {
        debug_log::clear_entries();
    }

    #[wasm_bindgen]
    pub fn set_debug_log_detached(&self, detached: bool) {
        app::enqueue_external_cmd(app::ExternalControlCmd::SetDebugLogDetached(detached));
    }

    #[wasm_bindgen]
    pub fn select_source(&self, source_key: &str) {
        use hardware::SourceKind;
        let kind = match source_key {
            "rtlsdr_usb" => Some(SourceKind::RtlSdrUsb),
            "rx888_usb" => Some(SourceKind::Rx888Usb),
            "sdrplay_usb" => Some(SourceKind::SdrplayUsb),
            "airspy_usb" => Some(SourceKind::AirspyUsb),
            "airspyhf_usb" => Some(SourceKind::AirspyHfUsb),
            "hackrf_usb" => Some(SourceKind::HackRfUsb),
            "pluto_usb" => Some(SourceKind::PlutoSdrUsb),
            "bladerf_usb" => Some(SourceKind::BladeRfUsb),
            "limesdr_usb" => Some(SourceKind::LimeSdrUsb),
            "funcube_usb" => Some(SourceKind::FuncubeAudioUsb),
            "websocket_iq" => Some(SourceKind::WebSocketIq),
            _ => None,
        };
        if let Some(k) = kind {
            app::enqueue_external_cmd(app::ExternalControlCmd::SelectSource(k));
        }
    }

    #[wasm_bindgen]
    pub fn set_ws_url(&self, url: &str) {
        app::enqueue_external_cmd(app::ExternalControlCmd::SetWsUrl(url.to_string()));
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

    #[wasm_bindgen]
    pub fn start_ism_decode(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::StartIsmDecode);
    }

    #[wasm_bindgen]
    pub fn stop_ism_decode(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::StopIsmDecode);
    }

    #[wasm_bindgen]
    pub fn set_ism_detached(&self, detached: bool) {
        app::enqueue_external_cmd(app::ExternalControlCmd::SetIsmDetached(detached));
    }

    #[wasm_bindgen]
    pub fn inject_ism_test_burst(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::InjectIsmSelfTest);
    }

    #[wasm_bindgen]
    pub fn start_hf_digital(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::StartHfDigital);
    }

    #[wasm_bindgen]
    pub fn stop_hf_digital(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::StopHfDigital);
    }

    #[wasm_bindgen]
    pub fn set_hf_digital_detached(&self, detached: bool) {
        app::enqueue_external_cmd(app::ExternalControlCmd::SetHfDigitalDetached(detached));
    }

    #[wasm_bindgen]
    pub fn select_hf_digital_mode(&self, mode_key: &str) {
        if let Some(m) = dsp::hf_digital::HfDigiMode::from_key(mode_key) {
            app::enqueue_external_cmd(app::ExternalControlCmd::SelectHfDigitalMode(m));
        }
    }

    #[wasm_bindgen]
    pub fn inject_hf_digital_test(&self, mode_key: &str) {
        let maybe_m = if mode_key.trim().is_empty() {
            None
        } else {
            dsp::hf_digital::HfDigiMode::from_key(mode_key)
        };
        app::enqueue_external_cmd(app::ExternalControlCmd::InjectHfDigitalSelfTest(maybe_m));
    }

    #[wasm_bindgen]
    pub fn start_sstv(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::StartSstv);
    }

    #[wasm_bindgen]
    pub fn stop_sstv(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::StopSstv);
    }

    #[wasm_bindgen]
    pub fn set_sstv_detached(&self, detached: bool) {
        app::enqueue_external_cmd(app::ExternalControlCmd::SetSstvDetached(detached));
    }

    #[wasm_bindgen]
    pub fn select_sstv_mode(&self, mode_key: &str) {
        let sel = if mode_key.trim().is_empty() || mode_key.trim().eq_ignore_ascii_case("auto") {
            dsp::sstv::SstvModeSelection::Auto
        } else if let Some(m) = dsp::sstv::SstvMode::from_key(mode_key) {
            dsp::sstv::SstvModeSelection::Manual(m)
        } else {
            return;
        };
        app::enqueue_external_cmd(app::ExternalControlCmd::SelectSstvMode(sel));
    }

    #[wasm_bindgen]
    pub fn inject_sstv_test(&self, mode_key: &str) {
        let maybe_sel = if mode_key.trim().is_empty() {
            None
        } else if mode_key.trim().eq_ignore_ascii_case("auto") {
            Some(dsp::sstv::SstvModeSelection::Auto)
        } else {
            dsp::sstv::SstvMode::from_key(mode_key).map(dsp::sstv::SstvModeSelection::Manual)
        };
        app::enqueue_external_cmd(app::ExternalControlCmd::InjectSstvSelfTest(maybe_sel));
    }

    #[wasm_bindgen]
    pub fn save_sstv_png(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::SaveSstvPng);
    }

    #[wasm_bindgen]
    pub fn select_demod_mode(&self, mode_key: &str) {
        use dsp::demod::DemodMode;
        let m = match mode_key.to_ascii_lowercase().as_str() {
            "wfm" => Some(DemodMode::Wfm),
            "nfm" => Some(DemodMode::Nfm),
            "am" => Some(DemodMode::Am),
            "usb" => Some(DemodMode::Usb),
            "lsb" => Some(DemodMode::Lsb),
            "cw" => Some(DemodMode::Cw),
            "raw" => Some(DemodMode::Raw),
            "dv" => Some(DemodMode::Dv),
            _ => None,
        };
        if let Some(mode) = m {
            app::enqueue_external_cmd(app::ExternalControlCmd::SelectDemodMode(mode));
        }
    }

    #[wasm_bindgen]
    pub fn inject_dv_test_burst(&self, proto_key: &str) {
        use dsp::digital_voice::DvProtocolFilter;
        let p = match proto_key.to_ascii_lowercase().as_str() {
            "dmr" => DvProtocolFilter::Dmr,
            "c4fm" | "ysf" => DvProtocolFilter::C4fmYsf,
            "dstar" | "d-star" => DvProtocolFilter::DStar,
            "p25" => DvProtocolFilter::P25,
            "nxdn" | "dpmr" => DvProtocolFilter::NxdnDpmr,
            "m17" => DvProtocolFilter::M17,
            _ => DvProtocolFilter::Auto,
        };
        app::enqueue_external_cmd(app::ExternalControlCmd::InjectDvSelfTest(p));
    }

    #[wasm_bindgen]
    pub fn set_voice_deinvert(
        &self,
        enabled: bool,
        carrier_hz: f32,
        split_band: bool,
        split_hz: f32,
    ) {
        app::enqueue_external_cmd(app::ExternalControlCmd::SetVoiceDeinvert {
            enabled,
            carrier_hz,
            split_band,
            split_hz,
        });
    }

    #[wasm_bindgen]
    pub fn inject_deinvert_test_burst(&self) {
        app::enqueue_external_cmd(app::ExternalControlCmd::InjectDeinvertSelfTest);
    }
}
