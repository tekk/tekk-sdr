use std::cell::RefCell;
use std::rc::Rc;

use egui::{Color32, CursorIcon, Margin, Pos2, Rect, Sense, Stroke};
use serde::{Deserialize, Serialize};
use web_time::Instant;

use crate::audio::{AudioOutputEngine, AudioSettings};
use crate::debug_log::{self, DebugLogSettings};
use crate::dsp::demod::DemodConfig;
use crate::dsp::hf_digital::{HfDigiMode, HfDigiOutputFormat, HfDigiSettings};
use crate::dsp::rtl433::IsmDecodeSettings;
use crate::dsp::sstv::{SstvModeSelection, SstvSettings};
use crate::dsp::DspPipeline;
use crate::freq_manager::{FrequencyBookmark, FrequencyManagerState};
use crate::geo_presets::GeoLocationInfo;
use crate::hardware::{js_bridge, HardwareController, SourceKind, SourceSettings};
use crate::recorder::{RecordMode, WavRecorder};
use crate::theme;
use crate::ui::debug_log_panel::{show_detached_debug_log_window, DebugLogUiActions};
use crate::ui::hf_digital_panel::{show_detached_hf_digital_window, HfDigiUiActions};
use crate::ui::ism_terminal::{show_detached_ism_terminal_window, IsmUiActions};
use crate::ui::sidebar::{show_sidebar, SidebarCollapseState};
use crate::ui::spectrum::{show_spectrum, DisplaySettings, SpectrumInteractionState};
use crate::ui::sstv_panel::{show_detached_sstv_window, SstvUiActions, SstvUiState};
use crate::ui::top_bar::{show_top_bar, TopBarState};
use crate::ui::waterfall::WaterfallView;

const STORAGE_KEY: &str = "tekksdr_sdrpp_state_v1";

#[derive(Debug, Clone, Serialize, Default)]
pub struct TelemetrySnapshot {
    pub renderer: String,
    pub running: bool,
    pub connecting: bool,
    pub source: String,
    pub status: String,
    pub transport: String,
    pub last_error: Option<String>,
    pub paired_usb_devices: Vec<String>,
    pub detected_device_model: Option<String>,
    pub detected_sdrplay_model: Option<String>,
    pub sample_rate_hz: u32,
    pub center_freq_hz: u64,
    pub vfo_freq_hz: u64,
    pub iq_samples_received: u64,
    pub bytes_per_sec: f64,
    pub snr_db: f32,
    pub rds_synced: bool,
    pub rds_pi: Option<String>,
    pub rds_ps: String,
    pub rds_rt: String,
    pub dv_synced: bool,
    pub dv_mode_badge: String,
    pub dv_source: String,
    pub dv_target: String,
    pub dv_voice_frames: u64,
    pub deinvert_enabled: bool,
    pub deinvert_badge: String,
    pub fft_min_bin_db: f32,
    pub fft_max_bin_db: f32,
    pub detected_location: String,
    pub verified_sources: String,
    pub bookmark_count: usize,
    pub hf_digi_running: bool,
    pub hf_digi_detached: bool,
    pub hf_digi_mode: String,
    pub hf_digi_spots_decoded: u64,
    pub hf_digi_last_spot: String,
    pub rade_synced: bool,
    pub sstv_running: bool,
    pub sstv_detached: bool,
    pub sstv_mode: String,
    pub sstv_detection: String,
    pub sstv_frames_decoded: u64,
    pub sstv_current_line: usize,
    pub ism_running: bool,
    pub ism_detached: bool,
    pub ism_packets_decoded: u64,
    pub ism_last_model: String,
    pub debug_log_entries: usize,
    pub debug_log_errors: u64,
}

pub enum ExternalControlCmd {
    SelectSource(SourceKind),
    SetWsUrl(String),
    TuneVfo(u64),
    Start,
    Stop,
    StartHfDigital,
    StopHfDigital,
    SetHfDigitalDetached(bool),
    SelectHfDigitalMode(HfDigiMode),
    InjectHfDigitalSelfTest(Option<HfDigiMode>),
    StartSstv,
    StopSstv,
    SetSstvDetached(bool),
    SelectSstvMode(SstvModeSelection),
    InjectSstvSelfTest(Option<SstvModeSelection>),
    SaveSstvPng,
    StartIsmDecode,
    StopIsmDecode,
    SetIsmDetached(bool),
    InjectIsmSelfTest,
    SelectDemodMode(crate::dsp::demod::DemodMode),
    InjectDvSelfTest(crate::dsp::digital_voice::DvProtocolFilter),
    SetVoiceDeinvert {
        enabled: bool,
        carrier_hz: f32,
        split_band: bool,
        split_hz: f32,
    },
    InjectDeinvertSelfTest,
    SetDebugLogDetached(bool),
}

thread_local! {
    static LATEST_TELEMETRY_JSON: RefCell<String> = RefCell::new("{}".to_string());
    static EXT_CMD_QUEUE: RefCell<Vec<ExternalControlCmd>> = const { RefCell::new(Vec::new()) };
    static ACTIVE_RENDERER_LABEL: RefCell<String> = RefCell::new("webgl".to_string());
}

pub fn set_active_renderer_label(label: &str) {
    ACTIVE_RENDERER_LABEL.with(|r| *r.borrow_mut() = label.to_string());
}

pub fn get_active_renderer_label() -> String {
    ACTIVE_RENDERER_LABEL.with(|r| r.borrow().clone())
}

pub fn has_pending_external_cmds() -> bool {
    EXT_CMD_QUEUE.with(|q| !q.borrow().is_empty())
}

pub fn read_latest_telemetry_json() -> String {
    LATEST_TELEMETRY_JSON.with(|c| c.borrow().clone())
}

pub fn enqueue_external_cmd(cmd: ExternalControlCmd) {
    EXT_CMD_QUEUE.with(|q| q.borrow_mut().push(cmd));
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedState {
    sidebar_open: bool,
    collapse: SidebarCollapseState,
    center_freq_hz: u64,
    vfo_freq_hz: u64,
    source: SourceSettings,
    demod: DemodConfig,
    audio: AudioSettings,
    display: DisplaySettings,
    freq_mgr: FrequencyManagerState,
    #[serde(default)]
    hf_digi: HfDigiSettings,
    #[serde(default)]
    sstv: SstvSettings,
    #[serde(default)]
    ism: IsmDecodeSettings,
    #[serde(default)]
    debug_log: DebugLogSettings,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            sidebar_open: true,
            collapse: SidebarCollapseState::default(),
            center_freq_hz: 100_100_000,
            vfo_freq_hz: 100_100_000,
            source: SourceSettings::default(),
            demod: DemodConfig::default(),
            audio: AudioSettings::default(),
            display: DisplaySettings::default(),
            freq_mgr: FrequencyManagerState::default(),
            hf_digi: HfDigiSettings::default(),
            sstv: SstvSettings::default(),
            ism: IsmDecodeSettings::default(),
            debug_log: DebugLogSettings::default(),
        }
    }
}

pub struct TekkSdrApp {
    sidebar_open: bool,
    collapse: SidebarCollapseState,
    center_freq_hz: u64,
    vfo_freq_hz: u64,

    source_cfg: SourceSettings,
    demod_cfg: DemodConfig,
    display_cfg: DisplaySettings,
    freq_mgr: FrequencyManagerState,
    recorder: WavRecorder,
    debug_log_cfg: DebugLogSettings,

    hardware: HardwareController,
    dsp: DspPipeline,
    audio: AudioOutputEngine,

    top_bar_state: TopBarState,
    spectrum_state: SpectrumInteractionState,
    waterfall: WaterfallView,
    sstv_ui_state: SstvUiState,
    pending_geo_update: Rc<RefCell<Option<GeoLocationInfo>>>,
    software_warning_dismissed: bool,
    webview_banner_dismissed: bool,
    mobile_layout_initialized: bool,
    known_usb_ids: Vec<u32>,
    auto_switched_funcube_once: bool,
    last_play_start_instant: Option<Instant>,

    last_fft_instant: Instant,
    last_rate_instant: Instant,
}

impl TekkSdrApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::new_with_storage(&cc.egui_ctx, cc.storage)
    }

    pub fn new_with_storage(
        egui_ctx: &egui::Context,
        storage: Option<&dyn eframe::Storage>,
    ) -> Self {
        debug_log::init_logger();
        theme::apply_sdrpp_dark_theme(egui_ctx);

        let mut persisted: PersistedState = storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();
        persisted.source.sanitize();
        js_bridge::js_set_usb_verbose_trace(persisted.debug_log.verbose_usb_transfers);

        let mut audio = AudioOutputEngine::default();
        audio.settings = persisted.audio;

        let mut dsp = DspPipeline::default();
        dsp.iq_invert = persisted.source.iq_invert;
        dsp.hf_digi.settings = persisted.hf_digi;
        dsp.sstv.settings = persisted.sstv;
        dsp.ism.settings = persisted.ism;

        let now = Instant::now();
        let mut app = Self {
            sidebar_open: persisted.sidebar_open,
            collapse: persisted.collapse,
            center_freq_hz: persisted.center_freq_hz,
            vfo_freq_hz: persisted.vfo_freq_hz,
            source_cfg: persisted.source,
            demod_cfg: persisted.demod,
            display_cfg: persisted.display,
            freq_mgr: persisted.freq_mgr,
            recorder: WavRecorder::default(),
            debug_log_cfg: persisted.debug_log,
            hardware: HardwareController::new(),
            dsp,
            audio,
            top_bar_state: TopBarState::default(),
            spectrum_state: SpectrumInteractionState::default(),
            waterfall: WaterfallView::default(),
            sstv_ui_state: SstvUiState::default(),
            pending_geo_update: Rc::new(RefCell::new(None)),
            software_warning_dismissed: false,
            webview_banner_dismissed: false,
            mobile_layout_initialized: false,
            known_usb_ids: Vec::new(),
            auto_switched_funcube_once: false,
            last_play_start_instant: None,
            last_fft_instant: now,
            last_rate_instant: now,
        };

        let _ = app.freq_mgr.migrate_schema();
        app.dsp
            .demod
            .rds
            .set_geo_central_eu(app.freq_mgr.is_central_europe_region());
        // Always refresh verified local RF frequencies on startup so opening TekkSDR anywhere
        // on Earth loads the user's current local spectrum automatically.
        app.refresh_geo_frequencies(egui_ctx, false);

        app
    }

    pub fn is_active_or_pending(&self) -> bool {
        let st = self.hardware.shared.borrow();
        st.running
            || st.connecting
            || !st.iq_chunks.is_empty()
            || self.pending_geo_update.borrow().is_some()
            || has_pending_external_cmds()
    }

    pub fn step_logic(&mut self, ctx: &egui::Context) {
        self.pump_dsp_and_telemetry(ctx);
    }

    #[cfg(test)]
    pub(crate) fn apply_test_mobile_scenario(&mut self, _ctx: &egui::Context, with_rds: bool) {
        use crate::geo_presets::LiveFmStation;
        let geo = GeoLocationInfo {
            city: "Banská Bystrica".into(),
            country_code: "SK".into(),
            continent_code: "EU".into(),
            latitude: 48.7386,
            longitude: 19.1477,
            fm_stations: vec![
                LiveFmStation {
                    name: "STVR Rádio Regina (Banská Bystrica - Suchá hora)".into(),
                    frequency_mhz: 101.5,
                    erp_kw: 100.0,
                    pi: "5960".into(),
                    source: "FMLIST/FMDX".into(),
                    ..Default::default()
                },
                LiveFmStation {
                    name: "BB FM Rádio (Banská Bystrica)".into(),
                    frequency_mhz: 100.3,
                    erp_kw: 0.05,
                    pi: "50B3".into(),
                    source: "FMLIST/FMDX".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        self.freq_mgr.apply_geo_location(&geo);
        if with_rds {
            self.dsp.demod.rds.snapshot.synced = true;
            self.dsp.demod.rds.snapshot.pi = Some(0x50B3);
            self.dsp.demod.rds.snapshot.ps = "BB FM   ".into();
            self.dsp.demod.rds.snapshot.radiotext = "BB FM Radio Banska Bystrica".into();
            self.dsp.demod.rds.snapshot.pty_label = "Pop Music";
            self.dsp.demod.rds.snapshot.tp = true;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_sidebar_open_for_test(&mut self, open: bool) {
        self.mobile_layout_initialized = true;
        self.sidebar_open = open;
    }

    pub fn save_to_storage(&mut self, storage: &mut dyn eframe::Storage) {
        let state = PersistedState {
            sidebar_open: self.sidebar_open,
            collapse: self.collapse.clone(),
            center_freq_hz: self.center_freq_hz,
            vfo_freq_hz: self.vfo_freq_hz,
            source: self.source_cfg.clone(),
            demod: self.demod_cfg.clone(),
            audio: self.audio.settings.clone(),
            display: self.display_cfg.clone(),
            freq_mgr: self.freq_mgr.clone(),
            hf_digi: self.dsp.hf_digi.settings.clone(),
            sstv: self.dsp.sstv.settings.clone(),
            ism: self.dsp.ism.settings.clone(),
            debug_log: self.debug_log_cfg.clone(),
        };
        eframe::set_value(storage, STORAGE_KEY, &state);
    }

    fn apply_debug_log_actions(&self, ctx: &egui::Context, act: DebugLogUiActions) {
        if !act.copy_report && !act.download_log {
            return;
        }
        let report = debug_log::build_diagnostic_report(
            &read_latest_telemetry_json(),
            &js_bridge::js_env_summary(),
            self.debug_log_cfg.min_level,
            &self.debug_log_cfg.filter_text,
        );
        if act.copy_report {
            ctx.copy_text(report.clone());
            js_bridge::js_copy_to_clipboard(&report);
            log::info!("[App] Copied diagnostic report ({} B) to clipboard", report.len());
        }
        if act.download_log {
            let tag = js_bridge::js_timestamp_tag();
            let fname = format!("tekksdr_debug_{tag}.log");
            js_bridge::js_download_file(&fname, "text/plain;charset=utf-8", report.as_bytes());
            log::info!("[App] Downloaded diagnostic log {fname} ({} B)", report.len());
        }
    }

    fn refresh_geo_frequencies(&mut self, ctx: &egui::Context, prefer_precise: bool) {
        if self.freq_mgr.locating_in_progress {
            return;
        }
        self.freq_mgr.locating_in_progress = true;
        #[cfg(target_arch = "wasm32")]
        {
            let slot = self.pending_geo_update.clone();
            let ctx_clone = ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(val) = js_bridge::js_fetch_local_rf_context(prefer_precise).await {
                    if let Some(json_str) = val.as_string() {
                        if let Ok(info) = serde_json::from_str::<GeoLocationInfo>(&json_str) {
                            *slot.borrow_mut() = Some(info);
                            ctx_clone.request_repaint();
                        }
                    }
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (ctx, prefer_precise);
            self.freq_mgr.locating_in_progress = false;
        }
    }

    fn effective_sample_rate(&self) -> u32 {
        let hw = self.hardware.shared.borrow();
        if hw.running {
            hw.effective_sample_rate_hz.max(8_000)
        } else {
            self.source_cfg.sample_rate_hz.max(8_000)
        }
    }

    /// Tunes the VFO using authentic SDR++ offset-tuning logic:
    /// shifts VFO within the visible baseband if it fits, otherwise retunes hardware LO cleanly.
    fn tune_vfo(&mut self, target_vfo_hz: u64) {
        let clamped = target_vfo_hz.clamp(10_000, 6_000_000_000);
        if clamped.abs_diff(self.vfo_freq_hz) > 25_000 {
            self.dsp.demod.rds.reset_station();
            self.dsp.demod.dv.reset_all();
        }
        self.vfo_freq_hz = clamped;

        let sr = self.effective_sample_rate() as i64;
        let half_usable = ((sr as f64) * 0.44) as i64;
        let half_bw = (self.demod_cfg.bandwidth_hz * 0.5) as i64;
        let max_offset = (half_usable - half_bw).max(0);

        let offset = clamped as i64 - self.center_freq_hz as i64;
        if self.display_cfg.lock_center_tuning || offset.abs() > max_offset {
            self.center_freq_hz = clamped;
            self.hardware.send_center_freq(self.center_freq_hz);
        }
    }

    fn set_center_frequency(&mut self, new_center_hz: u64) {
        let delta = new_center_hz as i64 - self.center_freq_hz as i64;
        if delta.unsigned_abs() > 25_000 {
            self.dsp.demod.rds.reset_station();
            self.dsp.demod.dv.reset_all();
        }
        self.center_freq_hz = new_center_hz.clamp(10_000, 6_000_000_000);
        self.vfo_freq_hz = (self.vfo_freq_hz as i64 + delta).clamp(10_000, 6_000_000_000) as u64;
        self.hardware.send_center_freq(self.center_freq_hz);
    }

    fn apply_bookmark(&mut self, bm: FrequencyBookmark) {
        self.demod_cfg.mode = bm.mode;
        self.demod_cfg.bandwidth_hz = bm.bandwidth_hz;
        self.demod_cfg.snap_interval_hz = bm.mode.default_snap_hz();
        if bm.mode != crate::dsp::demod::DemodMode::Wfm {
            self.dsp.demod.rds.reset_station();
        }
        if bm.mode != crate::dsp::demod::DemodMode::Dv {
            self.dsp.demod.dv.reset_all();
        }
        self.tune_vfo(bm.frequency_hz);
    }

    fn toggle_play_stop(&mut self, ctx: &egui::Context) {
        if self.hardware.is_running() {
            // Guard against accidental duplicate touch tap (<450 ms) while WebUSB chooser / open is connecting
            let only_connecting = {
                let st = self.hardware.shared.borrow();
                st.connecting && !st.running
            };
            if only_connecting
                && self
                    .last_play_start_instant
                    .map(|t| t.elapsed().as_millis() < 450)
                    .unwrap_or(false)
            {
                return;
            }
            self.dsp.demod.rds.reset_station();
            self.hardware.stop();
        } else {
            self.dsp.demod.rds.reset_station();
            self.last_play_start_instant = Some(Instant::now());
            self.audio.ensure_started();
            self.dsp.clear_buffers();
            self.hardware
                .start(self.source_cfg.clone(), self.center_freq_hz, ctx.clone());
        }
    }

    fn stop_and_download_recording(&mut self) {
        let tag = js_bridge::js_timestamp_tag();
        if let Some((filename, wav_bytes)) = self.recorder.stop_and_finalize(&tag) {
            js_bridge::js_download_file(&filename, "audio/wav", &wav_bytes);
        }
    }

    fn run_dv_self_test_with_audio(&mut self) {
        self.audio.ensure_started();
        let pcm_48k = self
            .dsp
            .demod
            .dv
            .run_self_test_burst(self.demod_cfg.dv_protocol);
        if pcm_48k.is_empty() {
            return;
        }
        self.recorder
            .push_audio_stereo(&pcm_48k, &pcm_48k, false);
        let gain = if self.audio.settings.muted {
            0.0
        } else {
            self.audio.settings.volume.clamp(0.0, 1.5)
        };
        let audio_sr = self.audio.sample_rate().clamp(8_000.0, 192_000.0);
        let ratio = (48_000.0 / audio_sr) as f64;
        let q = self.audio.queue_mut();
        let mut pos = 0.0f64;
        while (pos as usize) < pcm_48k.len() {
            let s = pcm_48k[pos as usize] * gain;
            q.push_back(s);
            q.push_back(s);
            pos += ratio;
        }
        self.audio.flush_to_browser();
    }

    fn run_deinvert_self_test_with_audio(&mut self) {
        self.audio.ensure_started();
        let pcm_48k = self
            .dsp
            .demod
            .deinverter
            .run_self_test_burst(&self.demod_cfg.deinvert);
        if pcm_48k.is_empty() {
            return;
        }
        self.recorder
            .push_audio_stereo(&pcm_48k, &pcm_48k, false);
        let gain = if self.audio.settings.muted {
            0.0
        } else {
            self.audio.settings.volume.clamp(0.0, 1.5)
        };
        let audio_sr = self.audio.sample_rate().clamp(8_000.0, 192_000.0);
        let ratio = (48_000.0 / audio_sr) as f64;
        let q = self.audio.queue_mut();
        let mut pos = 0.0f64;
        while (pos as usize) < pcm_48k.len() {
            let s = pcm_48k[pos as usize] * gain;
            q.push_back(s);
            q.push_back(s);
            pos += ratio;
        }
        self.audio.flush_to_browser();
    }

    fn run_hf_digi_self_test_with_audio(&mut self) {
        let ts = js_bridge::js_iso_local_time();
        let pcm_48k = self.dsp.hf_digi.run_self_test(self.vfo_freq_hz, &ts);
        if pcm_48k.is_empty() || !self.dsp.hf_digi.settings.listen_rade_voice {
            return;
        }
        self.audio.ensure_started();
        self.recorder
            .push_audio_stereo(&pcm_48k, &pcm_48k, false);
        let gain = if self.audio.settings.muted {
            0.0
        } else {
            self.audio.settings.volume.clamp(0.0, 1.5)
        };
        let audio_sr = self.audio.sample_rate().clamp(8_000.0, 192_000.0);
        let ratio = (48_000.0 / audio_sr) as f64;
        let q = self.audio.queue_mut();
        let mut pos = 0.0f64;
        while (pos as usize) < pcm_48k.len() {
            let s = pcm_48k[pos as usize] * gain;
            q.push_back(s);
            q.push_back(s);
            pos += ratio;
        }
        self.audio.flush_to_browser();
    }

    fn apply_hf_digi_ui_actions(&mut self, act: HfDigiUiActions) {
        if let Some((hz, dmode, bw)) = act.tune_preset {
            self.demod_cfg.mode = dmode;
            self.demod_cfg.bandwidth_hz = bw;
            self.demod_cfg.snap_interval_hz = dmode.default_snap_hz();
            self.tune_vfo(hz);
            self.dsp.hf_digi.set_running(true);
        }
        if act.toggle_hf_digi {
            let next = !self.dsp.hf_digi.running;
            self.dsp.hf_digi.set_running(next);
        }
        if act.run_self_test {
            self.run_hf_digi_self_test_with_audio();
        }
        if act.export_spots {
            let (default_name, body) = self.dsp.hf_digi.export_text();
            if !body.is_empty() {
                let tag = js_bridge::js_timestamp_tag();
                let (fname, mime) = match self.dsp.hf_digi.settings.output_format {
                    HfDigiOutputFormat::WsjtxColored => (
                        format!("tekksdr_wsjtx_ALL_{tag}.txt"),
                        "text/plain;charset=utf-8",
                    ),
                    HfDigiOutputFormat::JsonLines => (
                        format!("tekksdr_hf_digital_{tag}.jsonl"),
                        "application/x-ndjson",
                    ),
                };
                let _ = default_name;
                js_bridge::js_download_file(&fname, mime, body.as_bytes());
            }
        }
    }

    fn apply_sstv_ui_actions(&mut self, act: SstvUiActions) {
        if let Some((hz, dmode, bw)) = act.tune_preset {
            self.demod_cfg.mode = dmode;
            self.demod_cfg.bandwidth_hz = bw;
            self.demod_cfg.snap_interval_hz = dmode.default_snap_hz();
            self.tune_vfo(hz);
            self.dsp.sstv.set_running(true);
        }
        if act.toggle_sstv {
            let next = !self.dsp.sstv.running;
            self.dsp.sstv.set_running(next);
        }
        if act.run_self_test {
            self.dsp.sstv.run_self_test(
                self.vfo_freq_hz,
                &js_bridge::js_iso_local_time,
                &js_bridge::js_timestamp_tag,
            );
        }
        if act.save_png {
            let tag = js_bridge::js_timestamp_tag();
            if let Some((fname, png_bytes)) = self.dsp.sstv.export_current_png(&tag) {
                js_bridge::js_download_file(&fname, "image/png", &png_bytes);
                log::info!(
                    "[SSTV] Saved decoded SSTV image {} ({} B)",
                    fname,
                    png_bytes.len()
                );
            }
        }
    }

    fn apply_ism_ui_actions(&mut self, act: IsmUiActions) {
        if let Some(hz) = act.tune_ism_freq_hz {
            self.tune_vfo(hz);
        }
        if act.toggle_ism_decode {
            if self.dsp.ism.running {
                self.dsp.ism.stop();
            } else {
                self.dsp.ism.start(self.vfo_freq_hz);
            }
        }
        if act.run_self_test_iq {
            self.dsp
                .ism
                .run_self_test_iq_burst(self.vfo_freq_hz, &js_bridge::js_iso_local_time);
        }
        if act.export_ism_jsonl {
            let jsonl = self.dsp.ism.export_jsonl();
            if !jsonl.is_empty() {
                let tag = js_bridge::js_timestamp_tag();
                let fname = format!("tekksdr_rtl433_{tag}.jsonl");
                js_bridge::js_download_file(&fname, "application/x-ndjson", jsonl.as_bytes());
            }
        }
    }

    fn pump_dsp_and_telemetry(&mut self, ctx: &egui::Context) {
        if js_bridge::js_take_usb_hotplug_dirty() {
            self.hardware.refresh_paired_usb();
            ctx.request_repaint();
        }
        if js_bridge::js_take_hid_or_audio_hotplug_dirty() {
            self.hardware.refresh_paired_hid();
            self.hardware.refresh_audio_iq_inputs();
            ctx.request_repaint();
        }

        if !self.hardware.is_running() {
            let (auto_kind, auto_rsp_preset, auto_det_preset, hotplug_switch, rate_fixup) = {
                let mut st = self.hardware.shared.borrow_mut();
                let k = st.pending_autodetect_kind.take();
                let p = st.pending_sdrplay_preset.take();
                let det_p = st.pending_detected_preset.take();

                let newly_plugged = st
                    .paired_usb_devices
                    .iter()
                    .find(|d| !self.known_usb_ids.contains(&d.id))
                    .cloned();
                self.known_usb_ids = st.paired_usb_devices.iter().map(|d| d.id).collect();
                if st.paired_hid_devices.is_empty() {
                    self.auto_switched_funcube_once = false;
                }

                let has_cur_usb = st
                    .paired_usb_devices
                    .iter()
                    .any(|d| self.source_cfg.kind.matches_usb_device(d));
                let has_cur_funcube = self.source_cfg.kind == SourceKind::FuncubeAudioUsb
                    && (!st.paired_hid_devices.is_empty()
                        || has_cur_usb
                        || st
                            .detected_for_kind(SourceKind::FuncubeAudioUsb)
                            .is_some());

                let switch_target = if k.is_some() {
                    None
                } else if let Some(ref new_dev) = newly_plugged {
                    st.selected_usb_id = Some(new_dev.id);
                    SourceKind::detect_from_usb(new_dev).map(|dk| (Some(new_dev.id), dk))
                } else if self.source_cfg.kind != SourceKind::WebSocketIq
                    && !has_cur_usb
                    && !has_cur_funcube
                {
                    if let Some(first_usb) = st.paired_usb_devices.first().cloned() {
                        st.selected_usb_id = Some(first_usb.id);
                        SourceKind::detect_from_usb(&first_usb).map(|dk| (Some(first_usb.id), dk))
                    } else if !st.paired_hid_devices.is_empty() && !self.auto_switched_funcube_once {
                        self.auto_switched_funcube_once = true;
                        Some((None, SourceKind::FuncubeAudioUsb))
                    } else {
                        None
                    }
                } else {
                    None
                };

                let active_rate_fix = st
                    .detected_for_kind(self.source_cfg.kind)
                    .filter(|d| {
                        !d.supported_rates_hz.is_empty()
                            && !d.supported_rates_hz.contains(&self.source_cfg.sample_rate_hz)
                    })
                    .map(|d| d.recommended_rate_hz);

                (k, p, det_p, switch_target, active_rate_fix)
            };

            if let Some(new_kind) = auto_kind {
                log::info!(
                    "[TekkSDR] Auto-selected SDR source: {}",
                    new_kind.label()
                );
                self.source_cfg.kind = new_kind;
                self.source_cfg.sample_rate_hz = new_kind.default_sample_rate_hz();
                self.hardware.on_source_kind_changed(new_kind);
                ctx.request_repaint();
            } else if let Some((_usb_id, new_kind)) = hotplug_switch {
                if self.source_cfg.kind != new_kind {
                    log::info!(
                        "[TekkSDR] Auto-detected connected SDR -> switched source to {}",
                        new_kind.label()
                    );
                    self.source_cfg.kind = new_kind;
                    self.source_cfg.sample_rate_hz = new_kind.default_sample_rate_hz();
                    self.hardware.on_source_kind_changed(new_kind);
                    ctx.request_repaint();
                }
            }

            if let Some(det) = auto_det_preset {
                if det.kind == self.source_cfg.kind {
                    crate::hardware::autodetect::apply_detected_preset(&mut self.source_cfg, &det);
                    log::info!(
                        "[TekkSDR] Applied auto-detected presets for {} (rate={} S/s, state={})",
                        det.model_name,
                        self.source_cfg.sample_rate_hz,
                        det.state_badge
                    );
                    ctx.request_repaint();
                }
            } else if let Some(fix_sr) = rate_fixup {
                self.source_cfg.sample_rate_hz = fix_sr;
                ctx.request_repaint();
            }

            if let Some(rsp_model) = auto_rsp_preset {
                if self.source_cfg.kind == SourceKind::SdrplayUsb {
                    self.source_cfg.apply_sdrplay_model_preset(rsp_model);
                    log::info!(
                        "[SDRplay] Applied hardware presets for {} (rate={} S/s, gain={} dB, notch={}, bias_t={})",
                        rsp_model.display_name(),
                        self.source_cfg.sample_rate_hz,
                        self.source_cfg.sdrplay_gain_db,
                        rsp_model.has_notch(),
                        rsp_model.has_bias_tee()
                    );
                    ctx.request_repaint();
                }
            }
        }

        let maybe_geo = self.pending_geo_update.borrow_mut().take();
        if let Some(geo_info) = maybe_geo {
            log::info!(
                "[TekkSDR Geo] Populating Frequency Manager for {}",
                geo_info.display_badge()
            );
            self.freq_mgr.apply_geo_location(&geo_info);
            self.dsp
                .demod
                .rds
                .set_geo_central_eu(self.freq_mgr.is_central_europe_region());
            ctx.request_repaint();
        }

        let ext_cmds: Vec<ExternalControlCmd> =
            EXT_CMD_QUEUE.with(|q| q.borrow_mut().drain(..).collect());
        for cmd in ext_cmds {
            match cmd {
                ExternalControlCmd::SelectSource(k) => {
                    if !self.hardware.is_running() {
                        let clean = k.sanitize();
                        self.source_cfg.kind = clean;
                        self.source_cfg.sample_rate_hz = clean.default_sample_rate_hz();
                    }
                }
                ExternalControlCmd::SetWsUrl(url) => {
                    self.source_cfg.ws_url = url;
                }
                ExternalControlCmd::TuneVfo(hz) => {
                    self.tune_vfo(hz);
                }
                ExternalControlCmd::Start => {
                    if !self.hardware.is_running() {
                        self.toggle_play_stop(ctx);
                    }
                }
                ExternalControlCmd::Stop => {
                    if self.hardware.is_running() {
                        self.hardware.stop();
                    }
                }
                ExternalControlCmd::StartHfDigital => {
                    self.dsp.hf_digi.set_running(true);
                }
                ExternalControlCmd::StopHfDigital => {
                    self.dsp.hf_digi.set_running(false);
                }
                ExternalControlCmd::SetHfDigitalDetached(detached) => {
                    self.dsp.hf_digi.settings.terminal_detached = detached;
                }
                ExternalControlCmd::SelectHfDigitalMode(m) => {
                    self.dsp.hf_digi.settings.mode = m;
                }
                ExternalControlCmd::InjectHfDigitalSelfTest(maybe_m) => {
                    if let Some(m) = maybe_m {
                        self.dsp.hf_digi.settings.mode = m;
                    }
                    self.run_hf_digi_self_test_with_audio();
                }
                ExternalControlCmd::StartSstv => {
                    self.dsp.sstv.set_running(true);
                }
                ExternalControlCmd::StopSstv => {
                    self.dsp.sstv.set_running(false);
                }
                ExternalControlCmd::SetSstvDetached(detached) => {
                    self.dsp.sstv.settings.viewer_detached = detached;
                }
                ExternalControlCmd::SelectSstvMode(sel) => {
                    self.dsp.sstv.settings.mode_selection = sel;
                }
                ExternalControlCmd::InjectSstvSelfTest(maybe_sel) => {
                    if let Some(sel) = maybe_sel {
                        self.dsp.sstv.settings.mode_selection = sel;
                    }
                    self.dsp.sstv.run_self_test(
                        self.vfo_freq_hz,
                        &js_bridge::js_iso_local_time,
                        &js_bridge::js_timestamp_tag,
                    );
                }
                ExternalControlCmd::SaveSstvPng => {
                    let tag = js_bridge::js_timestamp_tag();
                    if let Some((fname, png_bytes)) = self.dsp.sstv.export_current_png(&tag) {
                        js_bridge::js_download_file(&fname, "image/png", &png_bytes);
                    }
                }
                ExternalControlCmd::StartIsmDecode => {
                    self.dsp.ism.start(self.vfo_freq_hz);
                }
                ExternalControlCmd::StopIsmDecode => {
                    self.dsp.ism.stop();
                }
                ExternalControlCmd::SetIsmDetached(detached) => {
                    self.dsp.ism.settings.terminal_detached = detached;
                }
                ExternalControlCmd::InjectIsmSelfTest => {
                    self.dsp
                        .ism
                        .run_self_test_iq_burst(self.vfo_freq_hz, &js_bridge::js_iso_local_time);
                }
                ExternalControlCmd::SelectDemodMode(m) => {
                    self.demod_cfg.mode = m;
                    self.demod_cfg.bandwidth_hz = m.default_bandwidth_hz();
                    self.demod_cfg.snap_interval_hz = m.default_snap_hz();
                }
                ExternalControlCmd::InjectDvSelfTest(proto) => {
                    self.demod_cfg.mode = crate::dsp::demod::DemodMode::Dv;
                    self.demod_cfg.dv_protocol = proto;
                    self.run_dv_self_test_with_audio();
                }
                ExternalControlCmd::SetVoiceDeinvert {
                    enabled,
                    carrier_hz,
                    split_band,
                    split_hz,
                } => {
                    if !self.demod_cfg.mode.supports_voice_deinvert() {
                        self.demod_cfg.mode = crate::dsp::demod::DemodMode::Nfm;
                        self.demod_cfg.bandwidth_hz = self.demod_cfg.mode.default_bandwidth_hz();
                        self.demod_cfg.snap_interval_hz = self.demod_cfg.mode.default_snap_hz();
                    }
                    self.demod_cfg.deinvert.enabled = enabled;
                    if carrier_hz > 0.0 {
                        self.demod_cfg.deinvert.carrier_hz = carrier_hz;
                    }
                    self.demod_cfg.deinvert.split_band = split_band;
                    if split_hz > 0.0 {
                        self.demod_cfg.deinvert.split_hz = split_hz;
                    }
                    self.demod_cfg.deinvert.sanitize();
                    self.demod_cfg.deinvert.preset =
                        crate::dsp::deinvert::DeinvertPreset::from_carrier_hz(
                            self.demod_cfg.deinvert.carrier_hz,
                        );
                    self.dsp.demod.deinverter.reset();
                }
                ExternalControlCmd::InjectDeinvertSelfTest => {
                    if !self.demod_cfg.mode.supports_voice_deinvert() {
                        self.demod_cfg.mode = crate::dsp::demod::DemodMode::Nfm;
                    }
                    self.demod_cfg.deinvert.enabled = true;
                    self.run_deinvert_self_test_with_audio();
                }
                ExternalControlCmd::SetDebugLogDetached(detached) => {
                    self.debug_log_cfg.detached = detached;
                }
            }
            ctx.request_repaint();
        }

        self.dsp.iq_invert = self.source_cfg.iq_invert;
        self.dsp.demod.rds.set_charset(self.demod_cfg.rds_charset);

        // Drain incoming IQ chunks from WebUSB / Network transport
        let (chunks, eff_sr, is_running) = {
            let mut st = self.hardware.shared.borrow_mut();
            let elapsed = self.last_rate_instant.elapsed().as_secs_f64();
            if elapsed >= 0.5 {
                st.bytes_per_sec = st.accum_bytes as f64 / elapsed;
                st.accum_bytes = 0;
                self.last_rate_instant = Instant::now();
            }
            let drained: Vec<_> = st.iq_chunks.drain(..).collect();
            let sr = if st.running {
                st.effective_sample_rate_hz
            } else {
                self.source_cfg.sample_rate_hz
            };
            (drained, sr.max(8_000) as f64, st.running)
        };

        let vfo_offset_hz = self.vfo_freq_hz as f64 - self.center_freq_hz as f64;
        let audio_sr = self.audio.sample_rate();
        let vol = self.audio.settings.volume;
        let muted = self.audio.settings.muted;

        for chunk in chunks {
            self.dsp.ingest_iq_chunk(
                chunk,
                eff_sr,
                vfo_offset_hz,
                self.vfo_freq_hz,
                &self.demod_cfg,
                audio_sr,
                &mut self.recorder,
                self.audio.queue_mut(),
                vol,
                muted,
            );
        }

        self.audio.flush_to_browser();

        if self.recorder.auto_stopped_limit {
            self.stop_and_download_recording();
        }

        while let Some((fname, png_bytes)) = self.dsp.sstv.pending_auto_saves.pop_front() {
            js_bridge::js_download_file(&fname, "image/png", &png_bytes);
            log::info!(
                "[SSTV] Auto-saved completed SSTV image {} ({} B)",
                fname,
                png_bytes.len()
            );
        }

        // Step FFT + Waterfall at configured FPS
        let min_fft_period = 1.0 / (self.display_cfg.fft_rate_fps.clamp(5, 120) as f64);
        if is_running && self.last_fft_instant.elapsed().as_secs_f64() >= min_fft_period {
            self.last_fft_instant = Instant::now();
            if self.dsp.step_fft(
                self.display_cfg.fft_size,
                self.display_cfg.fft_window,
                self.display_cfg.fft_smoothing,
                self.display_cfg.dc_spike_removal,
                self.display_cfg.peak_hold,
                vfo_offset_hz,
                self.demod_cfg.bandwidth_hz,
                eff_sr,
            ) {
                self.waterfall.push_fft_row(
                    ctx,
                    &self.dsp.spectrum.raw_waterfall_db,
                    self.display_cfg.fft_min_db,
                    self.display_cfg.fft_max_db,
                    self.display_cfg.colormap,
                );
            }
            ctx.request_repaint();
        }

        // Publish live telemetry snapshot for browser console / automated diagnostics
        let mut fft_min_bin = 0.0f32;
        let mut fft_max_bin = -150.0f32;
        if !self.dsp.spectrum.power_db.is_empty() {
            fft_min_bin = 100.0;
            for &v in &self.dsp.spectrum.power_db {
                fft_min_bin = fft_min_bin.min(v);
                fft_max_bin = fft_max_bin.max(v);
            }
        }
        let snap = {
            let st = self.hardware.shared.borrow();
            TelemetrySnapshot {
                renderer: get_active_renderer_label(),
                running: st.running,
                connecting: st.connecting,
                source: self.source_cfg.kind.label().to_string(),
                status: st.status_message.clone(),
                transport: st.active_transport_label.clone(),
                last_error: st.last_error.clone(),
                paired_usb_devices: st
                    .paired_usb_devices
                    .iter()
                    .map(|d| d.display_label())
                    .collect(),
                detected_device_model: st
                    .detected_for_kind(self.source_cfg.kind)
                    .map(|d| d.model_name.clone()),
                detected_sdrplay_model: st
                    .detected_sdrplay
                    .as_ref()
                    .map(|info| info.model.display_name().to_string()),
                sample_rate_hz: self.effective_sample_rate(),
                center_freq_hz: self.center_freq_hz,
                vfo_freq_hz: self.vfo_freq_hz,
                iq_samples_received: self.dsp.iq_samples_received,
                bytes_per_sec: st.bytes_per_sec,
                snr_db: self.dsp.snr_db,
                rds_synced: self.dsp.demod.rds.snapshot.synced,
                rds_pi: self.dsp.demod.rds.snapshot.pi_hex(),
                rds_ps: self.dsp.demod.rds.snapshot.display_ps().trim().to_string(),
                rds_rt: self.dsp.demod.rds.snapshot.radiotext.clone(),
                dv_synced: self.dsp.demod.dv.snapshot.synced,
                dv_mode_badge: self.dsp.demod.dv.snapshot.mode_badge.clone(),
                dv_source: self.dsp.demod.dv.snapshot.source_label.clone(),
                dv_target: self.dsp.demod.dv.snapshot.target_label.clone(),
                dv_voice_frames: self.dsp.demod.dv.snapshot.voice_frames_decoded,
                deinvert_enabled: self.demod_cfg.mode.supports_voice_deinvert()
                    && self.demod_cfg.deinvert.enabled,
                deinvert_badge: self.demod_cfg.deinvert.badge_text(),
                fft_min_bin_db: fft_min_bin,
                fft_max_bin_db: fft_max_bin,
                detected_location: self.freq_mgr.detected_location.clone(),
                verified_sources: self.freq_mgr.verified_sources_summary.clone(),
                bookmark_count: self.freq_mgr.bookmarks.len(),
                hf_digi_running: self.dsp.hf_digi.running,
                hf_digi_detached: self.dsp.hf_digi.settings.terminal_detached,
                hf_digi_mode: self.dsp.hf_digi.settings.mode.badge().to_string(),
                hf_digi_spots_decoded: self.dsp.hf_digi.total_decoded,
                hf_digi_last_spot: self.dsp.hf_digi.last_spot_summary.clone(),
                rade_synced: self.dsp.hf_digi.rade.telemetry.synced,
                sstv_running: self.dsp.sstv.running,
                sstv_detached: self.dsp.sstv.settings.viewer_detached,
                sstv_mode: self.dsp.sstv.active_mode.badge().to_string(),
                sstv_detection: self.dsp.sstv.detection_badge.to_string(),
                sstv_frames_decoded: self.dsp.sstv.frames_decoded,
                sstv_current_line: self.dsp.sstv.current_line,
                ism_running: self.dsp.ism.running,
                ism_detached: self.dsp.ism.settings.terminal_detached,
                ism_packets_decoded: self.dsp.ism.packets_decoded,
                ism_last_model: self.dsp.ism.last_decoded_model.clone(),
                debug_log_entries: debug_log::counts().0,
                debug_log_errors: debug_log::counts().2,
            }
        };
        if let Ok(json) = serde_json::to_string(&snap) {
            LATEST_TELEMETRY_JSON.with(|c| *c.borrow_mut() = json);
        }
    }

    pub fn show_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let screen_rect = ctx.content_rect();
        let screen_w = screen_rect.width().max(1.0);
        let screen_h = screen_rect.height().max(1.0);
        let is_mobile = screen_w < 860.0 || screen_h < 500.0;
        let is_portrait = screen_w < 540.0 && screen_h > screen_w;

        // Auto-collapse sidebar on initial mobile boot so Spectrum + Waterfall fill the landscape viewport cleanly
        if !self.mobile_layout_initialized && screen_w > 10.0 && screen_h > 10.0 {
            self.mobile_layout_initialized = true;
            if is_mobile {
                self.sidebar_open = false;
            }
        }

        let is_software_renderer = get_active_renderer_label() == "canvas2d";
        let show_sw_modal = is_software_renderer && !self.software_warning_dismissed;

        // Global keyboard shortcuts (when no text input or modal warning has focus)
        if !show_sw_modal && !ctx.egui_wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
                self.toggle_play_stop(&ctx);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Tab)) {
                self.sidebar_open = !self.sidebar_open;
            }
            let step = self.demod_cfg.snap_interval_hz.max(100);
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                self.tune_vfo(self.vfo_freq_hz.saturating_add(step));
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                self.tune_vfo(self.vfo_freq_hz.saturating_sub(step));
            }
        }

        // ====================================================================
        // TOP TOOLBAR (SDR++ Play/Stop, 10-Digit VFO, SNR Meter, Status)
        // ====================================================================
        let (is_running, is_connecting, bytes_per_sec) = {
            let st = self.hardware.shared.borrow();
            (st.running, st.connecting, st.bytes_per_sec)
        };
        let eff_sr = self.effective_sample_rate();

        let top_frame = egui::Frame::new()
            .fill(theme::BG_PANEL)
            .inner_margin(Margin::symmetric(if is_mobile { 6 } else { 8 }, if is_mobile { 4 } else { 5 }))
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE));

        let top_bar_h = if is_portrait {
            68.0
        } else if is_mobile {
            38.0
        } else {
            46.0
        };
        let live_pill_owned: Option<String> =
            if self.demod_cfg.mode == crate::dsp::demod::DemodMode::Wfm
                && self.dsp.demod.rds.snapshot.synced
            {
                Some(self.dsp.demod.rds.snapshot.display_ps().to_string())
            } else if self.demod_cfg.mode == crate::dsp::demod::DemodMode::Dv {
                self.dsp
                    .demod
                    .dv
                    .snapshot
                    .compact_pill()
                    .map(|p| format!("DV {p}"))
            } else {
                self.dsp
                    .hf_digi
                    .compact_top_pill()
                    .or_else(|| self.dsp.sstv.compact_top_pill())
                    .or_else(|| self.demod_cfg.deinvert_top_pill())
            };
        let live_rds_ps = live_pill_owned.as_deref();

        let top_actions = egui::Panel::top("sdrpp_top_toolbar")
            .exact_size(top_bar_h)
            .frame(top_frame)
            .show(ui, |ui| {
                show_top_bar(
                    ui,
                    &mut self.top_bar_state,
                    &mut self.sidebar_open,
                    is_running,
                    is_connecting,
                    self.vfo_freq_hz,
                    self.demod_cfg.snap_interval_hz,
                    self.dsp.snr_db,
                    self.source_cfg.kind.short_badge(),
                    eff_sr,
                    bytes_per_sec,
                    is_software_renderer,
                    is_mobile,
                    is_portrait,
                    live_rds_ps,
                )
            })
            .inner;

        if top_actions.toggle_play {
            self.toggle_play_stop(&ctx);
        }
        if let Some(f) = top_actions.new_vfo_freq_hz {
            self.tune_vfo(f);
        }
        if top_actions.show_software_renderer_info {
            self.software_warning_dismissed = false;
        }
        if top_actions.request_landscape_fullscreen {
            #[cfg(target_arch = "wasm32")]
            wasm_bindgen_futures::spawn_local(async move {
                let _ = js_bridge::js_request_landscape_fullscreen().await;
            });
        }

        // ====================================================================
        // MOBILE / COLLAPSED-SIDEBAR HARDWARE ALERT & ACTION BAR
        // Ensures WebUSB errors, Android WebView guidance, and SDRplay RAM-boot prompts
        // are immediately visible and actionable even when the left Source drawer is closed.
        // ====================================================================
        if !self.sidebar_open {
            let (hw_err, hw_status) = {
                let st = self.hardware.shared.borrow();
                (st.last_error.clone(), st.status_message.clone())
            };
            let webusb_supported = js_bridge::js_webusb_supported();
            let is_android = js_bridge::js_is_android();
            let is_android_wv = js_bridge::js_is_android_webview();

            let status_needs_action = hw_status.contains("click Play")
                || hw_status.contains("select it in Chrome");
            let show_no_webusb_hint = is_mobile
                && self.source_cfg.kind.is_webusb()
                && !webusb_supported
                && !self.webview_banner_dismissed;

            if hw_err.is_some() || status_needs_action || show_no_webusb_hint {
                let is_err = hw_err.is_some();
                let (bg_col, border_col, text_col, msg_text) = if let Some(ref err) = hw_err {
                    (
                        Color32::from_rgb(52, 20, 22),
                        theme::STOP_RED,
                        Color32::from_rgb(255, 190, 190),
                        err.clone(),
                    )
                } else if status_needs_action {
                    (
                        Color32::from_rgb(20, 44, 34),
                        theme::PLAY_GREEN,
                        Color32::from_rgb(185, 245, 205),
                        hw_status,
                    )
                } else if is_android_wv {
                    (
                        Color32::from_rgb(48, 36, 16),
                        theme::WARN_AMBER,
                        Color32::from_rgb(255, 224, 160),
                        "Android in-app browser disables WebUSB. Open in Google Chrome with USB-C OTG, or switch Source to WebSocket IQ.".to_string(),
                    )
                } else {
                    (
                        Color32::from_rgb(48, 36, 16),
                        theme::WARN_AMBER,
                        Color32::from_rgb(255, 224, 160),
                        if is_android {
                            "WebUSB is unavailable in this Android browser. Use Google Chrome / Edge over HTTPS with USB-C OTG, or switch Source to WebSocket IQ.".to_string()
                        } else {
                            "WebUSB is unavailable in this browser. Use Chrome / Edge over HTTPS, or switch Source to WebSocket IQ.".to_string()
                        },
                    )
                };

                let alert_frame = egui::Frame::new()
                    .fill(bg_col)
                    .inner_margin(Margin::symmetric(8, 5))
                    .stroke(Stroke::new(1.0, border_col));

                let mut open_source_drawer = false;
                let mut trigger_pair = false;
                let mut trigger_play = false;
                let mut trigger_open_chrome = false;
                let mut dismiss_alert = false;

                egui::Panel::top("sdrpp_collapsed_hw_alert_bar")
                    .frame(alert_frame)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            ui.label(egui::RichText::new(&msg_text).small().color(text_col));

                            if is_android && !webusb_supported {
                                let chrome_btn = egui::Button::new(
                                    egui::RichText::new("Open in Chrome")
                                        .small()
                                        .strong()
                                        .color(Color32::BLACK),
                                )
                                .fill(theme::WARN_AMBER);
                                if ui.add(chrome_btn).clicked() {
                                    trigger_open_chrome = true;
                                }
                            } else if status_needs_action {
                                let play_btn = egui::Button::new(
                                    egui::RichText::new("Connect Now")
                                        .small()
                                        .strong()
                                        .color(Color32::BLACK),
                                )
                                .fill(theme::PLAY_GREEN);
                                if ui.add(play_btn).clicked() {
                                    trigger_play = true;
                                }
                            } else if self.source_cfg.kind.is_webusb() && webusb_supported {
                                let pair_btn = egui::Button::new(
                                    egui::RichText::new("Pair USB SDR")
                                        .small()
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(theme::ACCENT_BLUE);
                                if ui.add(pair_btn).clicked() {
                                    trigger_pair = true;
                                }
                            }

                            if ui.small_button("Source").clicked() {
                                open_source_drawer = true;
                            }
                            if ui
                                .small_button("×")
                                .on_hover_text("Dismiss message")
                                .clicked()
                            {
                                dismiss_alert = true;
                            }
                        });
                    });

                if trigger_open_chrome {
                    js_bridge::js_open_in_android_chrome();
                }
                if trigger_play {
                    self.toggle_play_stop(&ctx);
                }
                if trigger_pair {
                    self.hardware.auto_detect_usb_device();
                }
                if open_source_drawer {
                    self.sidebar_open = true;
                    self.collapse.source_open = true;
                }
                if dismiss_alert {
                    if is_err {
                        self.hardware.shared.borrow_mut().last_error = None;
                    } else if status_needs_action {
                        self.hardware.shared.borrow_mut().status_message = "Idle".to_string();
                    } else {
                        self.webview_banner_dismissed = true;
                    }
                }
            }
        }

        // ====================================================================
        // LEFT MODULE SIDEBAR (Responsive Drawer on Mobile Portrait / Compact on Mobile Landscape)
        // ====================================================================
        let side_frame = egui::Frame::new()
            .fill(theme::BG_PANEL)
            .inner_margin(Margin::symmetric(6, 6))
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE));

        let (side_default, side_min, side_max) = if is_portrait {
            let full_drawer = (screen_w - 8.0).max(200.0);
            (full_drawer, (full_drawer - 20.0).max(180.0), full_drawer)
        } else if is_mobile {
            let max_l = (screen_w * 0.44).clamp(210.0, 285.0);
            (242.0f32.min(max_l), 205.0f32.min(max_l), max_l)
        } else {
            (300.0, 250.0, 440.0)
        };

        let prev_mode = self.demod_cfg.mode;
        let side_resp = egui::Panel::left("sdrpp_left_sidebar")
            .default_size(side_default)
            .size_range(side_min..=side_max)
            .frame(side_frame)
            .show_collapsible(ui, &mut self.sidebar_open, |ui| {
                show_sidebar(
                    ui,
                    &mut self.collapse,
                    &mut self.source_cfg,
                    &self.hardware,
                    &mut self.demod_cfg,
                    self.dsp.demod.stereo_pilot_locked,
                    &self.dsp.demod.rds.snapshot,
                    &self.dsp.demod.dv.snapshot,
                    self.dsp.demod.squelch.level_db(),
                    &mut self.audio,
                    &mut self.display_cfg,
                    &mut self.freq_mgr,
                    &mut self.recorder,
                    &mut self.dsp.hf_digi,
                    &mut self.dsp.sstv,
                    &mut self.sstv_ui_state,
                    &mut self.dsp.ism,
                    &mut self.debug_log_cfg,
                    self.vfo_freq_hz,
                    is_mobile,
                    is_portrait,
                )
            });

        if self.demod_cfg.mode != prev_mode {
            if self.demod_cfg.mode != crate::dsp::demod::DemodMode::Wfm {
                self.dsp.demod.rds.reset_station();
            }
            if self.demod_cfg.mode != crate::dsp::demod::DemodMode::Dv {
                self.dsp.demod.dv.reset_all();
            }
            if !self.demod_cfg.mode.supports_voice_deinvert() {
                self.dsp.demod.deinverter.reset();
            }
        }

        if let Some(inner) = side_resp {
            let act = inner.inner;
            if act.close_mobile_drawer {
                self.sidebar_open = false;
            }
            if act.reset_rds {
                self.dsp.demod.rds.reset_station();
            }
            if act.reset_dv {
                self.dsp.demod.dv.clear_history_and_state();
            }
            if act.test_dv_burst {
                self.run_dv_self_test_with_audio();
            }
            if act.test_deinvert_burst {
                self.run_deinvert_self_test_with_audio();
            }
            if act.source_gain_changed {
                self.hardware.send_gain_update(&self.source_cfg);
            }
            if act.clear_fft_peaks {
                self.dsp.spectrum.reset_peaks();
            }
            if act.auto_range_fft && !self.dsp.spectrum.power_db.is_empty() {
                let mut min_v = 100.0f32;
                let mut max_v = -200.0f32;
                for &v in &self.dsp.spectrum.power_db {
                    min_v = min_v.min(v);
                    max_v = max_v.max(v);
                }
                if max_v > min_v {
                    self.display_cfg.fft_min_db = (min_v - 6.0).clamp(-145.0, -25.0);
                    self.display_cfg.fft_max_db =
                        (max_v + 12.0).clamp(self.display_cfg.fft_min_db + 15.0, 20.0);
                }
            }
            if let Some(bm) = act.apply_bookmark {
                self.apply_bookmark(bm);
            }
            if act.refresh_geo_frequencies {
                self.refresh_geo_frequencies(&ctx, true);
            }
            if act.start_recording {
                let rec_sr = match self.recorder.mode {
                    RecordMode::Audio => self.audio.sample_rate().round() as u32,
                    RecordMode::Baseband => eff_sr,
                };
                let rec_freq = match self.recorder.mode {
                    RecordMode::Audio => self.vfo_freq_hz,
                    RecordMode::Baseband => self.center_freq_hz,
                };
                self.recorder.start(rec_sr, rec_freq);
            }
            if act.stop_recording {
                self.stop_and_download_recording();
            }
            self.apply_hf_digi_ui_actions(act.hf_digi);
            self.apply_sstv_ui_actions(act.sstv);
            self.apply_ism_ui_actions(act.ism);
            self.apply_debug_log_actions(&ctx, act.debug_log);
        }

        // ====================================================================
        // CENTRAL VIEWPORT (Spectrum FFT + Draggable Horizontal Splitter + GPU Waterfall)
        // ====================================================================
        let central_frame = egui::Frame::new()
            .fill(theme::BG_CANVAS)
            .inner_margin(Margin::ZERO);

        egui::CentralPanel::default()
            .frame(central_frame)
            .show(ui, |ui| {
                let full_rect = ui.available_rect_before_wrap();
                let _ = ui.allocate_rect(full_rect, Sense::hover());

                let (spec_rect, wf_rect) = if self.display_cfg.show_waterfall
                    && full_rect.height() > 140.0
                {
                    let splitter_h = 5.0;
                    let ratio = self.display_cfg.spectrum_ratio.clamp(0.18, 0.85);
                    let split_y = full_rect.top() + (full_rect.height() - splitter_h) * ratio;

                    let s_rect =
                        Rect::from_min_max(full_rect.min, Pos2::new(full_rect.right(), split_y));
                    let bar_rect = Rect::from_min_max(
                        Pos2::new(full_rect.left(), split_y),
                        Pos2::new(full_rect.right(), split_y + splitter_h),
                    );
                    let w_rect = Rect::from_min_max(
                        Pos2::new(full_rect.left(), split_y + splitter_h),
                        full_rect.max,
                    );

                    // Interactive SDR++ Horizontal Splitter Bar
                    let split_resp = ui.interact(
                        bar_rect,
                        ui.scope_id().with("spec_wf_splitter"),
                        Sense::drag(),
                    );
                    if split_resp.hovered() || split_resp.dragged() {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                    }
                    if split_resp.dragged() {
                        let new_y = split_y + split_resp.drag_delta().y;
                        self.display_cfg.spectrum_ratio = ((new_y - full_rect.top())
                            / (full_rect.height() - splitter_h).max(1.0))
                        .clamp(0.18, 0.85);
                    }

                    let bar_col = if split_resp.hovered() || split_resp.dragged() {
                        theme::ACCENT_BLUE
                    } else {
                        Color32::from_rgb(30, 35, 42)
                    };
                    ui.painter()
                        .rect_filled(bar_rect, egui::CornerRadius::ZERO, bar_col);

                    (s_rect, Some(w_rect))
                } else {
                    (full_rect, None)
                };

                let spec_actions = show_spectrum(
                    ui,
                    spec_rect,
                    &mut self.spectrum_state,
                    &mut self.display_cfg,
                    self.center_freq_hz,
                    self.vfo_freq_hz,
                    eff_sr,
                    &self.demod_cfg,
                    &self.dsp.spectrum.power_db,
                    &self.dsp.spectrum.peak_db,
                    &self.freq_mgr.bookmarks,
                    self.freq_mgr.show_bookmarks_in_spectrum,
                    self.freq_mgr.show_band_plan,
                    self.freq_mgr.band_plan_region,
                    Some(&self.dsp.demod.rds.snapshot),
                    is_mobile,
                );

                if let Some(f) = spec_actions.new_vfo_freq_hz {
                    self.tune_vfo(f);
                }
                if let Some(cf) = spec_actions.new_center_freq_hz {
                    self.set_center_frequency(cf);
                }
                if let Some(bw) = spec_actions.new_bandwidth_hz {
                    self.demod_cfg.bandwidth_hz = bw;
                }
                if let Some(bm) = spec_actions.apply_bookmark {
                    self.apply_bookmark(bm);
                }

                if let Some(w_rect) = wf_rect {
                    let (u0, u1) = self.display_cfg.visible_uv_range();
                    let sr_f = eff_sr as f64;
                    let full_start = self.center_freq_hz as f64 - 0.5 * sr_f;
                    let vis_start = full_start + (u0 as f64) * sr_f;
                    let vis_end = full_start + (u1 as f64) * sr_f;

                    if let Some(clicked_hz) = self.waterfall.show(
                        ui,
                        w_rect,
                        u0,
                        u1,
                        vis_start,
                        vis_end,
                        self.vfo_freq_hz,
                        self.display_cfg.fft_min_db,
                        self.display_cfg.fft_max_db,
                    ) {
                        let snapped = if self.demod_cfg.snap_interval_hz > 1 {
                            let s = self.demod_cfg.snap_interval_hz;
                            ((clicked_hz + s / 2) / s) * s
                        } else {
                            clicked_hz
                        };
                        self.tune_vfo(snapped);
                    }
                }
            });

        let detached_hf_act = show_detached_hf_digital_window(&ctx, &mut self.dsp.hf_digi);
        self.apply_hf_digi_ui_actions(detached_hf_act);

        let detached_sstv_act =
            show_detached_sstv_window(&ctx, &mut self.dsp.sstv, &mut self.sstv_ui_state);
        self.apply_sstv_ui_actions(detached_sstv_act);

        let detached_ism_act = show_detached_ism_terminal_window(
            &ctx,
            &mut self.dsp.ism,
            is_running,
            self.vfo_freq_hz,
        );
        self.apply_ism_ui_actions(detached_ism_act);

        let (transport_lbl, bps) = {
            let st = self.hardware.shared.borrow();
            (st.active_transport_label.clone(), st.bytes_per_sec)
        };
        let detached_dbg_act = show_detached_debug_log_window(
            &ctx,
            &mut self.debug_log_cfg,
            &transport_lbl,
            bps,
        );
        self.apply_debug_log_actions(&ctx, detached_dbg_act);

        if is_software_renderer && !self.software_warning_dismissed {
            self.show_software_renderer_warning_dialog(&ctx);
        }
    }

    fn show_software_renderer_warning_dialog(&mut self, ctx: &egui::Context) {
        let screen_rect = ctx.content_rect();
        egui::Area::new(egui::Id::unique("sw_renderer_modal_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen_rect.min)
            .show(ctx, |ui| {
                let (rect, _) =
                    ui.allocate_exact_size(screen_rect.size(), Sense::click_and_drag());
                ui.painter().rect_filled(
                    rect,
                    egui::CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(5, 7, 10, 165),
                );
            });

        let modal_frame = egui::Frame::new()
            .fill(theme::BG_PANEL)
            .stroke(Stroke::new(1.5, theme::WARN_AMBER))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(Margin::symmetric(16, 14));

        let dialog_w = (screen_rect.width() - 28.0).clamp(240.0, 450.0);
        egui::Window::new("⚠ Fallback Software-Rendering Mode")
            .id(egui::Id::unique("sw_renderer_warning_dialog"))
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .fixed_size(egui::vec2(dialog_w, 0.0))
            .frame(modal_frame)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;

                ui.label(
                    egui::RichText::new(
                        "TekkSDR is currently running in fallback software-rendering mode (HTML5 Canvas 2D) because WebGL / WebGL2 is unavailable in this browser.",
                    )
                    .color(theme::TEXT_PRIMARY)
                    .strong(),
                );

                ui.label(
                    egui::RichText::new(
                        "All WebUSB & Network SDR drivers, DSP demodulators, spectrum, and waterfall views remain functional, though high-rate rendering will use additional CPU instead of your GPU.",
                    )
                    .color(theme::TEXT_MUTED),
                );

                egui::Frame::new()
                    .fill(theme::BG_SUBPANEL)
                    .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                    .corner_radius(egui::CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(
                                "Tip: To enable GPU-accelerated WebGL2, turn on hardware/graphics acceleration in your browser settings (e.g. chrome://settings/system) or allow WebGL in privacy shields, then reload.",
                            )
                            .small()
                            .color(theme::TEXT_MUTED),
                        );
                    });

                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ok_btn = egui::Button::new(
                        egui::RichText::new("Continue in Software Mode")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(theme::ACCENT_BLUE)
                    .min_size(egui::vec2(180.0, 28.0));

                    let dismiss_key = ui.input(|i| {
                        i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape)
                    });
                    if ui.add(ok_btn).clicked() || dismiss_key {
                        self.software_warning_dismissed = true;
                    }
                });
            });
    }
}

impl eframe::App for TekkSdrApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.step_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show_ui(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_to_storage(storage);
    }

    #[cfg(target_arch = "wasm32")]
    fn as_any_mut(&mut self) -> Option<&mut dyn core::any::Any> {
        Some(&mut *self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_collapsed_sidebar_renders_hardware_alert_bar_and_debounces_play() {
        let ctx = egui::Context::default();
        let mut app = TekkSdrApp::new_with_storage(&ctx, None);

        // Simulate Android portrait viewport (390x844) -> sidebar auto-collapses on first frame
        let mut raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(390.0, 844.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input.clone(), |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out.textures_delta.clear();
        assert!(
            !app.sidebar_open,
            "mobile viewport should auto-collapse left sidebar on boot"
        );

        // Simulate a WebUSB connection error while sidebar is collapsed
        app.hardware.shared.borrow_mut().last_error =
            Some("Unable to claim USB interface 0 on Android OTG".to_string());
        raw_input.time = Some(0.1);
        let mut out2 = ctx.run_ui(raw_input, |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out2.textures_delta.clear();

        // Verify duplicate touch-tap debounce during initial `connecting && !running` state
        app.hardware.shared.borrow_mut().connecting = true;
        app.hardware.shared.borrow_mut().running = false;
        app.hardware.shared.borrow_mut().stop_flag = false;
        app.last_play_start_instant = Some(Instant::now());
        app.toggle_play_stop(&ctx);
        assert!(
            app.hardware.shared.borrow().connecting && !app.hardware.shared.borrow().stop_flag,
            "duplicate touch tap within 450 ms while connecting must not abort connection"
        );
    }

    #[test]
    fn dv_mode_renders_panel_top_pill_and_queues_synthesized_audio() {
        let ctx = egui::Context::default();
        let mut app = TekkSdrApp::new_with_storage(&ctx, None);
        app.demod_cfg.mode = crate::dsp::demod::DemodMode::Dv;
        app.demod_cfg.bandwidth_hz = crate::dsp::demod::DemodMode::Dv.default_bandwidth_hz();
        app.run_dv_self_test_with_audio();

        assert!(app.dsp.demod.dv.snapshot.synced);
        assert_eq!(app.dsp.demod.dv.snapshot.source_label, "2317001");
        assert_eq!(app.dsp.demod.dv.snapshot.target_label, "TG 231");
        assert!(!app.dsp.demod.dv.snapshot.recent_calls.is_empty());

        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 820.0),
            )),
            time: Some(0.2),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn hf_digital_module_renders_docked_detached_and_queues_rade_voice_audio() {
        let ctx = egui::Context::default();
        let mut app = TekkSdrApp::new_with_storage(&ctx, None);
        app.demod_cfg.mode = crate::dsp::demod::DemodMode::Usb;
        app.demod_cfg.bandwidth_hz = 3_000.0;
        app.vfo_freq_hz = 14_074_000;

        // 1. FT8 multi-station passband decode
        app.dsp.hf_digi.settings.mode = HfDigiMode::Ft8;
        app.run_hf_digi_self_test_with_audio();
        assert!(app.dsp.hf_digi.total_decoded >= 3);

        // 2. BPSK31 conversational Varicode decode
        app.dsp.hf_digi.settings.mode = HfDigiMode::Bpsk31;
        app.run_hf_digi_self_test_with_audio();
        assert!(app.dsp.hf_digi.psk_primary.live_text.contains("OM7TEK"));

        // 3. FreeDV RADE v2 voice decode & WebAudio queue output
        app.dsp.hf_digi.settings.mode = HfDigiMode::RadeV2;
        app.run_hf_digi_self_test_with_audio();
        assert!(app.dsp.hf_digi.rade.telemetry.synced);
        assert_eq!(app.dsp.hf_digi.rade.telemetry.eoo_callsign, "OM7TEK");

        // 4. Render both docked sidebar and detached Band Activity floating window
        let mut raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1366.0, 900.0),
            )),
            time: Some(0.3),
            ..Default::default()
        };
        let mut out1 = ctx.run_ui(raw_input.clone(), |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out1.textures_delta.clear();

        app.dsp.hf_digi.settings.terminal_detached = true;
        raw_input.time = Some(0.4);
        let mut out2 = ctx.run_ui(raw_input, |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out2.textures_delta.clear();
    }

    #[test]
    fn sstv_module_autodetects_renders_docked_detached_and_exports_png() {
        let ctx = egui::Context::default();
        let mut app = TekkSdrApp::new_with_storage(&ctx, None);
        app.demod_cfg.mode = crate::dsp::demod::DemodMode::Usb;
        app.demod_cfg.bandwidth_hz = 3_000.0;
        app.vfo_freq_hz = 14_230_000;

        app.dsp.sstv.settings.mode_selection = SstvModeSelection::Auto;
        app.dsp.sstv.run_self_test(
            app.vfo_freq_hz,
            &js_bridge::js_iso_local_time,
            &js_bridge::js_timestamp_tag,
        );
        assert_eq!(app.dsp.sstv.frames_decoded, 1);
        assert_eq!(app.dsp.sstv.detection_badge, "VIS Auto");
        let (fname, png_bytes) = app
            .dsp
            .sstv
            .export_current_png("test")
            .expect("savable SSTV PNG");
        assert!(fname.ends_with(".png"));
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        let mut raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1366.0, 920.0),
            )),
            time: Some(0.5),
            ..Default::default()
        };
        let mut out1 = ctx.run_ui(raw_input.clone(), |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out1.textures_delta.clear();

        app.dsp.sstv.settings.viewer_detached = true;
        raw_input.time = Some(0.6);
        let mut out2 = ctx.run_ui(raw_input, |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out2.textures_delta.clear();
    }

    #[test]
    fn voice_deinversion_ui_and_audio_pipeline_work_in_simple_and_split_band() {
        let ctx = egui::Context::default();
        let mut app = TekkSdrApp::new_with_storage(&ctx, None);
        app.demod_cfg.mode = crate::dsp::demod::DemodMode::Nfm;
        app.demod_cfg.bandwidth_hz = 12_500.0;
        app.demod_cfg.deinvert.enabled = true;
        app.demod_cfg.deinvert.carrier_hz = 2632.0;
        app.demod_cfg.deinvert.split_band = true;
        app.demod_cfg.deinvert.split_hz = 1200.0;

        app.run_deinvert_self_test_with_audio();
        assert_eq!(
            app.demod_cfg.deinvert_top_pill().as_deref(),
            Some("DEINV SPLIT 1200/2632 Hz")
        );

        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1366.0, 920.0),
            )),
            time: Some(0.7),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out.textures_delta.clear();
    }
}
