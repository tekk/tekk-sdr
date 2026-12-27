use std::cell::RefCell;
use std::rc::Rc;

use egui::{Color32, CursorIcon, Margin, Pos2, Rect, Sense, Stroke};
use serde::{Deserialize, Serialize};
use web_time::Instant;

use crate::audio::{AudioOutputEngine, AudioSettings};
use crate::dsp::demod::DemodConfig;
use crate::dsp::DspPipeline;
use crate::freq_manager::{FrequencyBookmark, FrequencyManagerState};
use crate::geo_presets::GeoLocationInfo;
use crate::hardware::{js_bridge, HardwareController, SourceKind, SourceSettings};
use crate::recorder::{RecordMode, WavRecorder};
use crate::theme;
use crate::ui::sidebar::{show_sidebar, SidebarCollapseState};
use crate::ui::spectrum::{show_spectrum, DisplaySettings, SpectrumInteractionState};
use crate::ui::top_bar::{show_top_bar, TopBarState};
use crate::ui::waterfall::WaterfallView;

const STORAGE_KEY: &str = "tekksdr_sdrpp_state_v1";

#[derive(Debug, Clone, Serialize, Default)]
pub struct TelemetrySnapshot {
    pub running: bool,
    pub connecting: bool,
    pub source: String,
    pub status: String,
    pub transport: String,
    pub last_error: Option<String>,
    pub paired_usb_devices: Vec<String>,
    pub sample_rate_hz: u32,
    pub center_freq_hz: u64,
    pub vfo_freq_hz: u64,
    pub iq_samples_received: u64,
    pub bytes_per_sec: f64,
    pub snr_db: f32,
    pub fft_min_bin_db: f32,
    pub fft_max_bin_db: f32,
    pub detected_location: String,
    pub bookmark_count: usize,
}

pub enum ExternalControlCmd {
    SelectSource(SourceKind),
    SetUsrpHost(String),
    TuneVfo(u64),
    Start,
    Stop,
}

thread_local! {
    static LATEST_TELEMETRY_JSON: RefCell<String> = RefCell::new("{}".to_string());
    static EXT_CMD_QUEUE: RefCell<Vec<ExternalControlCmd>> = const { RefCell::new(Vec::new()) };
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

    hardware: HardwareController,
    dsp: DspPipeline,
    audio: AudioOutputEngine,

    top_bar_state: TopBarState,
    spectrum_state: SpectrumInteractionState,
    waterfall: WaterfallView,
    pending_geo_update: Rc<RefCell<Option<GeoLocationInfo>>>,

    last_fft_instant: Instant,
    last_rate_instant: Instant,
}

impl TekkSdrApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_sdrpp_dark_theme(&cc.egui_ctx);

        let persisted: PersistedState = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        let mut audio = AudioOutputEngine::default();
        audio.settings = persisted.audio;

        let mut dsp = DspPipeline::default();
        dsp.iq_invert = persisted.source.iq_invert;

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
            hardware: HardwareController::new(),
            dsp,
            audio,
            top_bar_state: TopBarState::default(),
            spectrum_state: SpectrumInteractionState::default(),
            waterfall: WaterfallView::default(),
            pending_geo_update: Rc::new(RefCell::new(None)),
            last_fft_instant: now,
            last_rate_instant: now,
        };

        let needs_geo_refresh = app.freq_mgr.migrate_schema();
        if needs_geo_refresh || app.freq_mgr.detected_location.is_empty() {
            app.refresh_geo_frequencies(&cc.egui_ctx);
        }

        app
    }

    fn refresh_geo_frequencies(&mut self, ctx: &egui::Context) {
        if self.freq_mgr.locating_in_progress {
            return;
        }
        self.freq_mgr.locating_in_progress = true;
        #[cfg(target_arch = "wasm32")]
        {
            let slot = self.pending_geo_update.clone();
            let ctx_clone = ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(val) = js_bridge::js_fetch_local_rf_context().await {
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
            let _ = ctx;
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
        self.center_freq_hz = new_center_hz.clamp(10_000, 6_000_000_000);
        self.vfo_freq_hz = (self.vfo_freq_hz as i64 + delta).clamp(10_000, 6_000_000_000) as u64;
        self.hardware.send_center_freq(self.center_freq_hz);
    }

    fn apply_bookmark(&mut self, bm: FrequencyBookmark) {
        self.demod_cfg.mode = bm.mode;
        self.demod_cfg.bandwidth_hz = bm.bandwidth_hz;
        self.demod_cfg.snap_interval_hz = bm.mode.default_snap_hz();
        self.tune_vfo(bm.frequency_hz);
    }

    fn toggle_play_stop(&mut self, ctx: &egui::Context) {
        if self.hardware.is_running() {
            self.hardware.stop();
        } else {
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

    fn pump_dsp_and_telemetry(&mut self, ctx: &egui::Context) {
        let maybe_geo = self.pending_geo_update.borrow_mut().take();
        if let Some(geo_info) = maybe_geo {
            log::info!(
                "[TekkSDR Geo] Populating Frequency Manager for {}",
                geo_info.display_badge()
            );
            self.freq_mgr.apply_geo_location(&geo_info);
            ctx.request_repaint();
        }

        let ext_cmds: Vec<ExternalControlCmd> =
            EXT_CMD_QUEUE.with(|q| q.borrow_mut().drain(..).collect());
        for cmd in ext_cmds {
            match cmd {
                ExternalControlCmd::SelectSource(k) => {
                    if !self.hardware.is_running() {
                        self.source_cfg.kind = k;
                        if k == SourceKind::UsrpUhdNet {
                            self.source_cfg.sample_rate_hz = 2_000_000;
                        } else if k == SourceKind::RtlSdrUsb {
                            self.source_cfg.sample_rate_hz = 2_400_000;
                        }
                    }
                }
                ExternalControlCmd::SetUsrpHost(h) => {
                    self.source_cfg.usrp_host = h;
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
            }
            ctx.request_repaint();
        }

        self.dsp.iq_invert = self.source_cfg.iq_invert;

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
                sample_rate_hz: self.effective_sample_rate(),
                center_freq_hz: self.center_freq_hz,
                vfo_freq_hz: self.vfo_freq_hz,
                iq_samples_received: self.dsp.iq_samples_received,
                bytes_per_sec: st.bytes_per_sec,
                snr_db: self.dsp.snr_db,
                fft_min_bin_db: fft_min_bin,
                fft_max_bin_db: fft_max_bin,
                detected_location: self.freq_mgr.detected_location.clone(),
                bookmark_count: self.freq_mgr.bookmarks.len(),
            }
        };
        if let Ok(json) = serde_json::to_string(&snap) {
            LATEST_TELEMETRY_JSON.with(|c| *c.borrow_mut() = json);
        }
    }
}

impl eframe::App for TekkSdrApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump_dsp_and_telemetry(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Global keyboard shortcuts (when no text input has focus)
        if !ctx.egui_wants_keyboard_input() {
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
            .inner_margin(Margin::symmetric(8, 5))
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE));

        let top_actions = egui::Panel::top("sdrpp_top_toolbar")
            .exact_size(46.0)
            .frame(top_frame)
            .show(ui, |ui| {
                show_top_bar(
                    ui,
                    &mut self.top_bar_state,
                    &mut self.sidebar_open,
                    is_running,
                    is_connecting,
                    self.vfo_freq_hz,
                    self.dsp.snr_db,
                    self.source_cfg.kind.short_badge(),
                    eff_sr,
                    bytes_per_sec,
                )
            })
            .inner;

        if top_actions.toggle_play {
            self.toggle_play_stop(&ctx);
        }
        if let Some(f) = top_actions.new_vfo_freq_hz {
            self.tune_vfo(f);
        }

        // ====================================================================
        // LEFT MODULE SIDEBAR (Fixed Order: Source, Radio, Audio, Display, FreqMgr, Recorder)
        // ====================================================================
        let side_frame = egui::Frame::new()
            .fill(theme::BG_PANEL)
            .inner_margin(Margin::symmetric(6, 6))
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE));

        let side_resp = egui::Panel::left("sdrpp_left_sidebar")
            .default_size(300.0)
            .size_range(250.0..=440.0)
            .frame(side_frame)
            .show_collapsible(ui, &mut self.sidebar_open, |ui| {
                show_sidebar(
                    ui,
                    &mut self.collapse,
                    &mut self.source_cfg,
                    &self.hardware,
                    &mut self.demod_cfg,
                    self.dsp.demod.stereo_pilot_locked,
                    self.dsp.demod.squelch.level_db(),
                    &mut self.audio,
                    &mut self.display_cfg,
                    &mut self.freq_mgr,
                    &mut self.recorder,
                    self.vfo_freq_hz,
                )
            });

        if let Some(inner) = side_resp {
            let act = inner.inner;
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
                self.refresh_geo_frequencies(&ctx);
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
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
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
        };
        eframe::set_value(storage, STORAGE_KEY, &state);
    }

    #[cfg(target_arch = "wasm32")]
    fn as_any_mut(&mut self) -> Option<&mut dyn core::any::Any> {
        Some(&mut *self)
    }
}
