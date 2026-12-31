//! Pure-Rust real-time **SSTV Image Decoder (`SSTV`)** with dual **VIS Header + Free-Run Sync**
//! auto-detection across 16 modes (`Martin`, `Scottie`, `PD / ISS`, `Robot`, `Wraase SC2`, `Pasokon`),
//! automatic frequency offset compensation (`AFC`), live slant (`ppm`) correction, image gallery,
//! and lossless PNG export.

pub mod modes_png;

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

pub use modes_png::{
    encode_rgb24_png, render_test_card_rgb, synthesize_sstv_audio_12k, SstvColorEncoding, SstvMode,
    SstvModeSelection, SstvModeSpec, SSTV_SR,
};
use modes_png::{freq_to_level255, sstv_ycrcb_to_rgb};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SstvSettings {
    pub mode_selection: SstvModeSelection,
    #[serde(default = "default_true")]
    pub afc_enabled: bool,
    pub auto_save_png: bool,
    pub slant_ppm: f32,
    pub viewer_detached: bool,
}

impl Default for SstvSettings {
    fn default() -> Self {
        Self {
            mode_selection: SstvModeSelection::Auto,
            afc_enabled: true,
            auto_save_png: false,
            slant_ppm: 0.0,
            viewer_detached: false,
        }
    }
}

/// Completed or captured SSTV frame stored in the in-memory gallery.
#[derive(Debug, Clone)]
pub struct DecodedSstvFrame {
    pub id: u64,
    pub mode: SstvMode,
    pub detection_method: &'static str,
    pub dial_freq_hz: u64,
    pub utc_timestamp: String,
    pub afc_offset_hz: f32,
    pub width: usize,
    pub height: usize,
    pub lines_decoded: usize,
    /// RGB24 pixel buffer (`width * height * 3` bytes).
    pub rgb: Vec<u8>,
}

impl DecodedSstvFrame {
    pub fn suggested_filename(&self, tag: &str) -> String {
        let mhz = self.dial_freq_hz as f64 / 1_000_000.0;
        format!("tekksdr_sstv_{}_{:.3}MHz_{tag}.png", self.mode.file_slug(), mhz)
    }

    pub fn to_png_bytes(&self) -> Vec<u8> {
        let meta = format!(
            "TekkSDR SSTV {} ({}x{}, {}) @ {:.6} MHz UTC {} AFC {:+.1} Hz",
            self.mode.badge(),
            self.width,
            self.height,
            self.detection_method,
            self.dial_freq_hz as f64 / 1_000_000.0,
            self.utc_timestamp,
            self.afc_offset_hz
        );
        encode_rgb24_png(self.width, self.height, &self.rgb, &meta)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisSearchState {
    Idle,
    Leader1 { count: usize },
    Break1200 { count: usize },
    Leader2 { count: usize },
    VisBits { sample_in_vis: usize },
}

/// Real-time 31-tap Blackman complex bandpass (`1750 ± 820 Hz`) Hilbert FM discriminator at `12 000 Hz`.
struct SstvFmDiscriminator {
    taps: [f32; 31],
    hist: [Complex32; 31],
    head: usize,
    lo_phase: f32,
    prev_z: Complex32,
    post_f1: f32,
    post_f2: f32,
    pub env_level: f32,
}

impl Default for SstvFmDiscriminator {
    fn default() -> Self {
        let mut taps = [0.0f32; 31];
        let fc = 840.0 / SSTV_SR;
        let mid = 15.0f32;
        let mut sum = 0.0f32;
        for (i, tap) in taps.iter_mut().enumerate() {
            let x = (i as f32) - mid;
            let sinc = if x.abs() < 1e-6 {
                2.0 * fc
            } else {
                (TAU * fc * x).sin() / (PI * x)
            };
            let w = 0.42 - 0.5 * (TAU * (i as f32) / 30.0).cos()
                + 0.08 * (2.0 * TAU * (i as f32) / 30.0).cos();
            *tap = sinc * w;
            sum += *tap;
        }
        for tap in &mut taps {
            *tap /= sum;
        }
        Self {
            taps,
            hist: [Complex32::new(0.0, 0.0); 31],
            head: 0,
            lo_phase: 0.0,
            prev_z: Complex32::new(1e-6, 0.0),
            post_f1: 1750.0,
            post_f2: 1750.0,
            env_level: 1e-5,
        }
    }
}

impl SstvFmDiscriminator {
    fn reset(&mut self) {
        self.hist = [Complex32::new(0.0, 0.0); 31];
        self.head = 0;
        self.lo_phase = 0.0;
        self.prev_z = Complex32::new(1e-6, 0.0);
        self.post_f1 = 1750.0;
        self.post_f2 = 1750.0;
    }

    #[inline]
    fn step(&mut self, sample: f32) -> f32 {
        let (s, c) = self.lo_phase.sin_cos();
        let mixed = Complex32::new(sample * c, -sample * s) * 2.0;
        self.lo_phase += TAU * 1750.0 / SSTV_SR;
        if self.lo_phase >= TAU {
            self.lo_phase -= TAU;
        }

        self.hist[self.head] = mixed;
        let mut z = Complex32::new(0.0, 0.0);
        let mut idx = self.head;
        for &tap in &self.taps {
            z += self.hist[idx] * tap;
            idx = if idx == 0 { 30 } else { idx - 1 };
        }
        self.head = (self.head + 1) % 31;

        let mag = z.norm();
        self.env_level = 0.985 * self.env_level + 0.015 * mag;
        let prod = z * self.prev_z.conj();
        self.prev_z = if mag > 1e-7 { z / mag } else { z };

        let dphi = prod.im.atan2(prod.re);
        let raw_hz = (1750.0 + dphi * (SSTV_SR / TAU)).clamp(900.0, 2600.0);

        // Two-pole ~1.3 kHz video LPF preserves sharp SSTV pixel edges while rejecting discriminator spikes
        self.post_f1 += 0.52 * (raw_hz - self.post_f1);
        self.post_f2 += 0.52 * (self.post_f1 - self.post_f2);
        self.post_f2
    }
}

/// Complete real-time SSTV decoder, auto-detector, slant re-renderer, and gallery manager.
pub struct SstvDecoderEngine {
    pub running: bool,
    pub settings: SstvSettings,

    // Active frame state
    pub active_receiving: bool,
    pub active_mode: SstvMode,
    pub detection_badge: &'static str,
    pub last_vis_code: Option<u8>,
    pub afc_offset_hz: f32,
    pub current_line: usize,
    pub live_width: usize,
    pub live_height: usize,
    pub live_rgb: Vec<u8>,
    /// Bumped whenever `live_rgb` or selected gallery frame changes so `egui` refreshes the GPU texture!
    pub texture_generation: u64,

    // Gallery of completed / saved images (`0 = newest`) & auto-save queue
    pub gallery: VecDeque<DecodedSstvFrame>,
    /// `None` = display live buffer; `Some(idx)` = inspect `gallery[idx]`.
    pub selected_gallery_index: Option<usize>,
    pub pending_auto_saves: VecDeque<(String, Vec<u8>)>,
    pub frames_decoded: u64,

    // Raw demodulated frequency trace of the active frame (`12 000 Hz`) for live Slant (`ppm`) re-rendering!
    frame_freq_trace: Vec<f32>,
    last_rendered_slant_ppm: f32,

    // Resampler (`audio_sr` -> `12 000 Hz`) & FM discriminator
    decim_phase: f64,
    decim_acc: f32,
    decim_cnt: u32,
    buf_12k: Vec<f32>,
    discrim: SstvFmDiscriminator,

    // VIS digital header detector
    vis_state: VisSearchState,
    vis_leader_freq_acc: f64,
    vis_leader_freq_cnt: usize,
    vis_bit_buf: Vec<f32>,

    // Free-Run horizontal sync pulse period tracker (mid-transmission auto-detection)
    sample_counter: u64,
    in_sync_pulse: bool,
    sync_pulse_start: u64,
    recent_sync_edges: VecDeque<u64>,

    // Active block sample accumulator (`12 000 Hz` post-AFC instantaneous frequency)
    scottie_ate_start_sync: bool,
    block_samples: Vec<f32>,
    block_target_exact: f64,
    block_frac_rem: f64,
    robot36_prev_ry: Vec<f32>,
    robot36_prev_by: Vec<f32>,
    active_dial_hz: u64,
    active_started_utc: String,
}

impl Default for SstvDecoderEngine {
    fn default() -> Self {
        let m = SstvMode::MartinM1;
        let sp = m.spec();
        Self {
            running: false,
            settings: SstvSettings::default(),
            active_receiving: false,
            active_mode: m,
            detection_badge: "Idle",
            last_vis_code: None,
            afc_offset_hz: 0.0,
            current_line: 0,
            live_width: sp.width,
            live_height: sp.height,
            live_rgb: vec![16; sp.width * sp.height * 3],
            texture_generation: 1,
            gallery: VecDeque::with_capacity(12),
            selected_gallery_index: None,
            pending_auto_saves: VecDeque::new(),
            frames_decoded: 0,
            frame_freq_trace: Vec::new(),
            last_rendered_slant_ppm: 0.0,
            decim_phase: 0.0,
            decim_acc: 0.0,
            decim_cnt: 0,
            buf_12k: Vec::with_capacity(1024),
            discrim: SstvFmDiscriminator::default(),
            vis_state: VisSearchState::Idle,
            vis_leader_freq_acc: 0.0,
            vis_leader_freq_cnt: 0,
            vis_bit_buf: Vec::with_capacity(300 * 12),
            sample_counter: 0,
            in_sync_pulse: false,
            sync_pulse_start: 0,
            recent_sync_edges: VecDeque::with_capacity(10),
            scottie_ate_start_sync: false,
            block_samples: Vec::with_capacity(14_000),
            block_target_exact: (sp.block_ms as f64) * 12.0,
            block_frac_rem: 0.0,
            robot36_prev_ry: vec![128.0; sp.width],
            robot36_prev_by: vec![128.0; sp.width],
            active_dial_hz: 14_230_000,
            active_started_utc: String::new(),
        }
    }
}

impl SstvDecoderEngine {
    pub fn set_running(&mut self, run: bool) {
        if self.running != run {
            self.running = run;
            self.active_receiving = false;
            self.vis_state = VisSearchState::Idle;
            self.recent_sync_edges.clear();
            self.block_samples.clear();
            self.discrim.reset();
            self.detection_badge = if run { "Waiting VIS / Sync" } else { "Idle" };
        }
    }

    pub fn clear_all(&mut self) {
        self.active_receiving = false;
        self.current_line = 0;
        self.last_vis_code = None;
        self.afc_offset_hz = 0.0;
        self.live_rgb.fill(16);
        self.frame_freq_trace.clear();
        self.gallery.clear();
        self.selected_gallery_index = None;
        self.vis_state = VisSearchState::Idle;
        self.recent_sync_edges.clear();
        self.block_samples.clear();
        self.texture_generation = self.texture_generation.wrapping_add(1);
    }

    /// Compact top-toolbar pill text while SSTV is actively decoding or just completed an image.
    pub fn compact_top_pill(&self) -> Option<String> {
        if !self.running {
            return None;
        }
        if self.active_receiving && self.live_height > 0 {
            let pct = ((self.current_line * 100) / self.live_height).min(100);
            return Some(format!("SSTV {} {pct}%", self.active_mode.badge()));
        }
        if let Some(latest) = self.gallery.front() {
            return Some(format!("SSTV {} ({}×{})", latest.mode.badge(), latest.width, latest.height));
        }
        None
    }

    /// Re-renders the active/most-recent frame when the user adjusts `settings.slant_ppm`!
    pub fn sync_slant_if_changed(&mut self) {
        if (self.settings.slant_ppm - self.last_rendered_slant_ppm).abs() < 0.5 {
            return;
        }
        self.last_rendered_slant_ppm = self.settings.slant_ppm;
        if self.frame_freq_trace.is_empty() {
            return;
        }
        let trace = self.frame_freq_trace.clone();
        let mode = self.active_mode;
        let sp = mode.spec();
        let slant_scale = 1.0 + (self.settings.slant_ppm as f64) * 1e-6;
        let block_exact = (sp.block_ms as f64) * 0.001 * (SSTV_SR as f64) * slant_scale;

        self.live_width = sp.width;
        self.live_height = sp.height;
        self.live_rgb = vec![16u8; sp.width * sp.height * 3];
        self.robot36_prev_ry = vec![128.0; sp.width];
        self.robot36_prev_by = vec![128.0; sp.width];

        let mut pos = if sp.encoding == SstvColorEncoding::ScottieGbr {
            (sp.sync_ms * 0.001 * SSTV_SR).round() as usize
        } else {
            0usize
        };
        let mut frac = 0.0f64;
        let mut y = 0usize;
        while y < sp.height && pos < trace.len() {
            let exact = block_exact + frac;
            let n = exact.floor() as usize;
            frac = exact - (n as f64);
            if pos + n > trace.len() || n < 32 {
                break;
            }
            Self::decode_block_into_rgb(
                mode,
                &sp,
                y,
                &trace[pos..pos + n],
                &mut self.live_rgb,
                &mut self.robot36_prev_ry,
                &mut self.robot36_prev_by,
            );
            pos += n;
            y += sp.lines_per_block;
        }
        self.current_line = y.min(sp.height);
        if self.selected_gallery_index == Some(0) {
            if let Some(front) = self.gallery.front_mut() {
                if front.mode == mode && front.width == sp.width && front.height == sp.height {
                    front.rgb.copy_from_slice(&self.live_rgb);
                }
            }
        }
        self.texture_generation = self.texture_generation.wrapping_add(1);
    }

    /// Returns `(width, height, &rgb_bytes, label)` for whichever image is currently displayed in UI.
    pub fn displayed_image(&self) -> (usize, usize, &[u8], String) {
        if let Some(idx) = self.selected_gallery_index {
            if let Some(fr) = self.gallery.get(idx) {
                let lbl = format!(
                    "#{} {} ({}×{}) · {} · {:.3} MHz",
                    fr.id,
                    fr.mode.badge(),
                    fr.width,
                    fr.height,
                    fr.detection_method,
                    fr.dial_freq_hz as f64 / 1_000_000.0
                );
                return (fr.width, fr.height, &fr.rgb, lbl);
            }
        }
        let lbl = if self.active_receiving {
            format!(
                "LIVE {} ({}/{}) · {}",
                self.active_mode.badge(),
                self.current_line,
                self.live_height,
                self.detection_badge
            )
        } else if self.current_line > 0 {
            format!(
                "{} ({}×{}) · {}",
                self.active_mode.badge(),
                self.live_width,
                self.live_height,
                self.detection_badge
            )
        } else {
            "Waiting for SSTV VIS header or horizontal sync...".to_string()
        };
        (self.live_width, self.live_height, &self.live_rgb, lbl)
    }

    /// Exports the currently displayed image (either selected gallery frame or current live/partial buffer) as PNG!
    pub fn export_current_png(&self, tag: &str) -> Option<(String, Vec<u8>)> {
        if let Some(idx) = self.selected_gallery_index {
            if let Some(fr) = self.gallery.get(idx) {
                return Some((fr.suggested_filename(tag), fr.to_png_bytes()));
            }
        }
        if self.current_line == 0 && self.gallery.is_empty() {
            return None;
        }
        if self.current_line == 0 {
            if let Some(fr) = self.gallery.front() {
                return Some((fr.suggested_filename(tag), fr.to_png_bytes()));
            }
        }
        let mhz = self.active_dial_hz as f64 / 1_000_000.0;
        let fname = format!(
            "tekksdr_sstv_{}_{:.3}MHz_{tag}.png",
            self.active_mode.file_slug(),
            mhz
        );
        let meta = format!(
            "TekkSDR SSTV {} ({}x{}, {}/{} lines, {}) @ {:.6} MHz AFC {:+.1} Hz",
            self.active_mode.badge(),
            self.live_width,
            self.live_height,
            self.current_line,
            self.live_height,
            self.detection_badge,
            mhz,
            self.afc_offset_hz
        );
        let png = encode_rgb24_png(self.live_width, self.live_height, &self.live_rgb, &meta);
        Some((fname, png))
    }

    pub fn has_savable_image(&self) -> bool {
        self.current_line > 0 || !self.gallery.is_empty()
    }

    /// Ingests demodulated stereo SSB (`USB`/`LSB`) or `NFM` audio at `audio_sr` (typically `48 000 Hz`).
    pub fn process_demod_audio(
        &mut self,
        audio_left: &[f32],
        audio_right: &[f32],
        audio_sr: f32,
        vfo_freq_hz: u64,
        now_utc_fn: &dyn Fn() -> String,
        tag_fn: &dyn Fn() -> String,
    ) {
        if !self.running || audio_left.is_empty() {
            return;
        }
        let step = (SSTV_SR as f64) / (audio_sr.max(SSTV_SR) as f64);
        self.buf_12k.clear();
        let n = audio_left.len().min(audio_right.len());
        for i in 0..n {
            let mono = 0.5 * (audio_left[i] + audio_right[i]);
            self.decim_acc += mono;
            self.decim_cnt += 1;
            self.decim_phase += step;
            if self.decim_phase >= 1.0 {
                self.decim_phase -= 1.0;
                self.buf_12k
                    .push(self.decim_acc / (self.decim_cnt.max(1) as f32));
                self.decim_acc = 0.0;
                self.decim_cnt = 0;
            }
        }
        if !self.buf_12k.is_empty() {
            let c12 = self.buf_12k.clone();
            self.process_12k(&c12, vfo_freq_hz, now_utc_fn, tag_fn);
        }
    }

    /// Core `12 000 Hz` SSTV FM discriminator, VIS header detector, Free-Run sync detector, and pixel engine.
    pub fn process_12k(
        &mut self,
        samples_12k: &[f32],
        vfo_freq_hz: u64,
        now_utc_fn: &dyn Fn() -> String,
        tag_fn: &dyn Fn() -> String,
    ) {
        for &s in samples_12k {
            let raw_f = self.discrim.step(s);
            self.sample_counter = self.sample_counter.wrapping_add(1);

            // 1. Always run VIS Header Detector in parallel (so a new transmission preempts cleanly!)
            if let Some((vis_mode, vis_code, measured_afc)) = self.step_vis_detector(raw_f) {
                let chosen = match self.settings.mode_selection {
                    SstvModeSelection::Auto => vis_mode,
                    SstvModeSelection::Manual(m) => m,
                };
                self.begin_new_frame(
                    chosen,
                    Some(vis_code),
                    if self.settings.afc_enabled {
                        measured_afc
                    } else {
                        0.0
                    },
                    "VIS Auto",
                    vfo_freq_hz,
                    &now_utc_fn(),
                );
                continue;
            }

            let corr_f = if self.settings.afc_enabled {
                raw_f - self.afc_offset_hz
            } else {
                raw_f
            };

            // 2. When not actively receiving a frame, watch horizontal 1200 Hz sync pulses for Free-Run Auto-Detect!
            if !self.active_receiving {
                self.step_free_run_sync_detector(corr_f, vfo_freq_hz, now_utc_fn);
                continue;
            }

            // 3. Actively capturing frame scanlines!
            self.frame_freq_trace.push(corr_f);

            let sp = self.active_mode.spec();
            if sp.encoding == SstvColorEncoding::ScottieGbr && !self.scottie_ate_start_sync {
                self.block_samples.push(corr_f);
                let start_sync_len = (sp.sync_ms * 0.001 * SSTV_SR).round() as usize;
                if self.block_samples.len() >= start_sync_len {
                    self.block_samples.clear();
                    self.scottie_ate_start_sync = true;
                }
                continue;
            }

            self.block_samples.push(corr_f);
            let target_n = (self.block_target_exact + self.block_frac_rem).floor() as usize;
            if self.block_samples.len() >= target_n.max(32) {
                self.block_frac_rem =
                    (self.block_target_exact + self.block_frac_rem) - (target_n as f64);
                Self::decode_block_into_rgb(
                    self.active_mode,
                    &sp,
                    self.current_line,
                    &self.block_samples[..target_n],
                    &mut self.live_rgb,
                    &mut self.robot36_prev_ry,
                    &mut self.robot36_prev_by,
                );
                self.block_samples.clear();
                self.current_line = (self.current_line + sp.lines_per_block).min(sp.height);
                self.texture_generation = self.texture_generation.wrapping_add(1);

                if self.current_line >= sp.height {
                    self.finalize_completed_frame(tag_fn);
                }
            }
        }
    }

    fn begin_new_frame(
        &mut self,
        mode: SstvMode,
        vis_code: Option<u8>,
        afc_hz: f32,
        method: &'static str,
        vfo_freq_hz: u64,
        utc_str: &str,
    ) {
        let sp = mode.spec();
        self.active_receiving = true;
        self.active_mode = mode;
        self.last_vis_code = vis_code;
        self.afc_offset_hz = afc_hz.clamp(-110.0, 110.0);
        self.detection_badge = method;
        self.current_line = 0;
        self.live_width = sp.width;
        self.live_height = sp.height;
        self.live_rgb = vec![16u8; sp.width * sp.height * 3];
        self.frame_freq_trace.clear();
        self.frame_freq_trace
            .reserve(((sp.height / sp.lines_per_block) as f32 * sp.block_ms * 12.0) as usize + 512);
        self.last_rendered_slant_ppm = self.settings.slant_ppm;
        let slant_scale = 1.0 + (self.settings.slant_ppm as f64) * 1e-6;
        self.block_target_exact = (sp.block_ms as f64) * 0.001 * (SSTV_SR as f64) * slant_scale;
        self.block_frac_rem = 0.0;
        self.block_samples.clear();
        self.scottie_ate_start_sync = false;
        self.robot36_prev_ry = vec![128.0; sp.width];
        self.robot36_prev_by = vec![128.0; sp.width];
        self.active_dial_hz = vfo_freq_hz;
        self.active_started_utc = utc_str.to_string();
        self.selected_gallery_index = None;
        self.recent_sync_edges.clear();
        self.texture_generation = self.texture_generation.wrapping_add(1);
    }

    fn finalize_completed_frame(&mut self, tag_fn: &dyn Fn() -> String) {
        self.active_receiving = false;
        self.frames_decoded = self.frames_decoded.saturating_add(1);
        let frame = DecodedSstvFrame {
            id: self.frames_decoded,
            mode: self.active_mode,
            detection_method: self.detection_badge,
            dial_freq_hz: self.active_dial_hz,
            utc_timestamp: self.active_started_utc.clone(),
            afc_offset_hz: self.afc_offset_hz,
            width: self.live_width,
            height: self.live_height,
            lines_decoded: self.current_line,
            rgb: self.live_rgb.clone(),
        };
        if self.settings.auto_save_png {
            let fname = frame.suggested_filename(&tag_fn());
            let png = frame.to_png_bytes();
            self.pending_auto_saves.push_back((fname, png));
        }
        if self.gallery.len() >= 12 {
            self.gallery.pop_back();
        }
        self.gallery.push_front(frame);
        self.selected_gallery_index = Some(0);
        self.texture_generation = self.texture_generation.wrapping_add(1);
    }

    /// Detects `[Leader 1900 Hz] -> [Break 10 ms 1200 Hz] -> [Leader 1900 Hz] -> [Start 30 ms 1200 Hz] -> [8 VIS bits] -> [Stop 30 ms 1200 Hz]`.
    /// Uses the `1 550 Hz` 50%-slew midpoint for transitions between `1 900 Hz` and `1 200 Hz` so FIR/LPF rise/fall times never abort detection.
    fn step_vis_detector(&mut self, raw_f: f32) -> Option<(SstvMode, u8, f32)> {
        let in_leader_band = (1760.0..=2040.0).contains(&raw_f);
        let below_mid = (960.0..1550.0).contains(&raw_f);

        match self.vis_state {
            VisSearchState::Idle => {
                if in_leader_band {
                    self.vis_leader_freq_acc = raw_f as f64;
                    self.vis_leader_freq_cnt = 1;
                    self.vis_state = VisSearchState::Leader1 { count: 1 };
                }
            }
            VisSearchState::Leader1 { count } => {
                if in_leader_band {
                    if (1820.0..=1980.0).contains(&raw_f) {
                        self.vis_leader_freq_acc += raw_f as f64;
                        self.vis_leader_freq_cnt += 1;
                    }
                    self.vis_state = VisSearchState::Leader1 { count: count + 1 };
                } else if count >= 900 && (1550.0..1760.0).contains(&raw_f) {
                    // Slew transition 1900 -> 1200 Hz
                    self.vis_state = VisSearchState::Leader1 { count };
                } else if below_mid && count >= 900 {
                    // Crossed 1550 Hz midpoint into 10 ms 1200 Hz VIS break!
                    self.vis_state = VisSearchState::Break1200 { count: 1 };
                } else {
                    self.vis_state = VisSearchState::Idle;
                }
            }
            VisSearchState::Break1200 { count } => {
                if below_mid && count <= 300 {
                    self.vis_state = VisSearchState::Break1200 { count: count + 1 };
                } else if (45..=260).contains(&count) && raw_f >= 1550.0 && raw_f <= 2040.0 {
                    // Crossed 1550 Hz midpoint back up into second 300 ms 1900 Hz leader!
                    self.vis_state = VisSearchState::Leader2 { count: 1 };
                } else {
                    self.vis_state = VisSearchState::Idle;
                }
            }
            VisSearchState::Leader2 { count } => {
                if raw_f >= 1550.0 && raw_f <= 2040.0 {
                    if count > 36 && (1820.0..=1980.0).contains(&raw_f) {
                        self.vis_leader_freq_acc += raw_f as f64;
                        self.vis_leader_freq_cnt += 1;
                    }
                    self.vis_state = VisSearchState::Leader2 { count: count + 1 };
                } else if below_mid && count >= 1200 {
                    // Crossed 1550 Hz midpoint into 30 ms VIS Start Bit!
                    self.vis_bit_buf.clear();
                    self.vis_bit_buf.push(raw_f);
                    self.vis_state = VisSearchState::VisBits { sample_in_vis: 1 };
                } else {
                    self.vis_state = VisSearchState::Idle;
                }
            }
            VisSearchState::VisBits { sample_in_vis } => {
                self.vis_bit_buf.push(raw_f);
                let next = sample_in_vis + 1;
                // 10 bit cells * 30 ms * 12 samples/ms = 3 600 samples total (Start + 7 Data + Parity + Stop)
                if next >= 3_600 {
                    self.vis_state = VisSearchState::Idle;
                    let afc = if self.vis_leader_freq_cnt > 100 {
                        ((self.vis_leader_freq_acc / self.vis_leader_freq_cnt as f64) as f32
                            - 1900.0)
                            .clamp(-100.0, 100.0)
                    } else {
                        0.0
                    };

                    // Verify Start Bit (cell 0) and Stop Bit (cell 9) center averages are ~1200 Hz
                    let cell_avg = |cell: usize| -> f32 {
                        let c0 = cell * 360 + 60;
                        let c1 = cell * 360 + 300;
                        let slice = &self.vis_bit_buf[c0..c1];
                        (slice.iter().copied().sum::<f32>() / (slice.len() as f32)) - afc
                    };
                    let start_f = cell_avg(0);
                    let stop_f = cell_avg(9);
                    if !(1080.0..=1320.0).contains(&start_f) || !(1080.0..=1340.0).contains(&stop_f)
                    {
                        return None;
                    }

                    // Decode 8 data+parity bits (`1100 Hz => 1`, `1300 Hz => 0`, decision threshold `1200 Hz`)
                    let mut bits = [0u8; 8];
                    let mut margins = [0.0f32; 8];
                    for b in 0..8 {
                        let f = cell_avg(1 + b);
                        let diff = 1200.0 - f; // positive => <1200 Hz => '1'
                        bits[b] = u8::from(diff > 0.0);
                        margins[b] = diff.abs();
                    }

                    let parity_sum: u8 = bits.iter().sum::<u8>() & 1;
                    if parity_sum != 0 {
                        // Single weak-bit soft-decision recovery if weakest bit margin < 35 Hz
                        if let Some((weak_i, &m)) = margins
                            .iter()
                            .enumerate()
                            .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                        {
                            if m < 35.0 {
                                bits[weak_i] ^= 1;
                            } else {
                                return None;
                            }
                        }
                    }

                    let mut vis7 = 0u8;
                    for b in 0..7 {
                        vis7 |= bits[b] << b;
                    }
                    if let Some(mode) = SstvMode::from_vis_code(vis7) {
                        return Some((mode, vis7, afc));
                    }
                } else {
                    self.vis_state = VisSearchState::VisBits {
                        sample_in_vis: next,
                    };
                }
            }
        }
        None
    }

    /// Free-Run horizontal sync-period auto-detector: locks onto an ongoing SSTV transmission
    /// within 3 sync pulses even when the initial 1-second VIS header was missed!
    fn step_free_run_sync_detector(
        &mut self,
        corr_f: f32,
        vfo_freq_hz: u64,
        now_utc_fn: &dyn Fn() -> String,
    ) {
        let is_sync = (950.0..=1350.0).contains(&corr_f) && self.discrim.env_level > 0.015;
        if is_sync {
            if !self.in_sync_pulse {
                self.in_sync_pulse = true;
                self.sync_pulse_start = self.sample_counter;
            }
        } else if self.in_sync_pulse {
            self.in_sync_pulse = false;
            let width_ms =
                ((self.sample_counter - self.sync_pulse_start) as f32 / SSTV_SR) * 1000.0;
            // Valid SSTV horizontal sync pulses span 3.8 .. 25.5 ms
            if (3.8..=25.5).contains(&width_ms) {
                self.recent_sync_edges.push_back(self.sync_pulse_start);
                if self.recent_sync_edges.len() > 6 {
                    self.recent_sync_edges.pop_front();
                }

                if self.recent_sync_edges.len() >= 3 {
                    let edges: Vec<u64> = self.recent_sync_edges.iter().copied().collect();
                    let mut diffs_ms: Vec<f32> = edges
                        .windows(2)
                        .map(|w| ((w[1] - w[0]) as f32 / SSTV_SR) * 1000.0)
                        .collect();
                    diffs_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    let med_ms = diffs_ms[diffs_ms.len() / 2];
                    let consistent = diffs_ms
                        .iter()
                        .all(|&d| (d - med_ms).abs() <= med_ms * 0.015);
                    if consistent {
                        let matched = match self.settings.mode_selection {
                            SstvModeSelection::Auto => SstvMode::from_free_run_sync_period(med_ms),
                            SstvModeSelection::Manual(m) => {
                                let target = m.spec().block_ms;
                                if (med_ms - target).abs() <= target * 0.02 {
                                    Some(m)
                                } else {
                                    None
                                }
                            }
                        };
                        if let Some(mode) = matched {
                            let sp = mode.spec();
                            self.begin_new_frame(
                                mode,
                                None,
                                self.afc_offset_hz,
                                "Sync Auto",
                                vfo_freq_hz,
                                &now_utc_fn(),
                            );
                            if sp.encoding == SstvColorEncoding::ScottieGbr {
                                // In Scottie, the falling edge of the 9 ms sync is directly followed by 1.5 ms porch + Red;
                                // mark start sync eaten and pad Green+Blue offset so subsequent syncs align cleanly!
                                self.scottie_ate_start_sync = true;
                                let pre_sync_samples =
                                    ((2.0 * sp.sep_ms + 2.0 * sp.chan_ms + sp.sync_ms)
                                        * 0.001
                                        * SSTV_SR)
                                        .round() as usize;
                                self.block_samples.resize(pre_sync_samples, 1500.0);
                            } else {
                                let sync_samples = (sp.sync_ms * 0.001 * SSTV_SR).round() as usize;
                                self.block_samples.resize(sync_samples, 1200.0);
                            }
                        }
                    }
                }
            }
        }
    }

    fn sample_channel_slice(
        block: &[f32],
        start_ms: f32,
        dur_ms: f32,
        width: usize,
        out: &mut [f32],
    ) {
        let s0 = (start_ms * 0.001 * SSTV_SR) as f32;
        let span = (dur_ms * 0.001 * SSTV_SR).max(1.0);
        let n = block.len();
        for x in 0..width {
            let a = ((s0 + (x as f32) * span / (width as f32)).floor() as usize).min(n.saturating_sub(1));
            let b = ((s0 + ((x + 1) as f32) * span / (width as f32)).ceil() as usize)
                .clamp(a + 1, n);
            let sum: f32 = block[a..b].iter().copied().sum();
            let avg_f = sum / ((b - a) as f32);
            out[x] = freq_to_level255(avg_f);
        }
    }

    fn decode_block_into_rgb(
        mode: SstvMode,
        sp: &SstvModeSpec,
        y: usize,
        block: &[f32],
        rgb: &mut [u8],
        robot36_ry: &mut [f32],
        robot36_by: &mut [f32],
    ) {
        let w = sp.width;
        if y >= sp.height || block.is_empty() {
            return;
        }
        let mut c1 = vec![0.0f32; w];
        let mut c2 = vec![0.0f32; w];
        let mut c3 = vec![0.0f32; w];
        let mut c4 = vec![0.0f32; w];

        match sp.encoding {
            SstvColorEncoding::MartinGbr => {
                let g0 = sp.sync_ms + sp.porch_ms;
                let b0 = g0 + sp.chan_ms + sp.sep_ms;
                let r0 = b0 + sp.chan_ms + sp.sep_ms;
                Self::sample_channel_slice(block, g0, sp.chan_ms, w, &mut c1);
                Self::sample_channel_slice(block, b0, sp.chan_ms, w, &mut c2);
                Self::sample_channel_slice(block, r0, sp.chan_ms, w, &mut c3);
                for x in 0..w {
                    let idx = (y * w + x) * 3;
                    rgb[idx] = c3[x].round() as u8;
                    rgb[idx + 1] = c1[x].round() as u8;
                    rgb[idx + 2] = c2[x].round() as u8;
                }
            }
            SstvColorEncoding::ScottieGbr => {
                let g0 = sp.sep_ms;
                let b0 = g0 + sp.chan_ms + sp.sep_ms;
                let r0 = b0 + sp.chan_ms + sp.sync_ms + sp.porch_ms;
                Self::sample_channel_slice(block, g0, sp.chan_ms, w, &mut c1);
                Self::sample_channel_slice(block, b0, sp.chan_ms, w, &mut c2);
                Self::sample_channel_slice(block, r0, sp.chan_ms, w, &mut c3);
                for x in 0..w {
                    let idx = (y * w + x) * 3;
                    rgb[idx] = c3[x].round() as u8;
                    rgb[idx + 1] = c1[x].round() as u8;
                    rgb[idx + 2] = c2[x].round() as u8;
                }
            }
            SstvColorEncoding::SequentialRgb => {
                let r0 = sp.sync_ms + sp.porch_ms;
                let g0 = r0 + sp.chan_ms + sp.sep_ms;
                let b0 = g0 + sp.chan_ms + sp.sep_ms;
                Self::sample_channel_slice(block, r0, sp.chan_ms, w, &mut c1);
                Self::sample_channel_slice(block, g0, sp.chan_ms, w, &mut c2);
                Self::sample_channel_slice(block, b0, sp.chan_ms, w, &mut c3);
                let _ = mode;
                for x in 0..w {
                    let idx = (y * w + x) * 3;
                    rgb[idx] = c1[x].round() as u8;
                    rgb[idx + 1] = c2[x].round() as u8;
                    rgb[idx + 2] = c3[x].round() as u8;
                }
            }
            SstvColorEncoding::PdYcrcbPair => {
                let y0_t = sp.sync_ms + sp.porch_ms;
                let ry_t = y0_t + sp.chan_ms;
                let by_t = ry_t + sp.chan_ms;
                let y1_t = by_t + sp.chan_ms;
                Self::sample_channel_slice(block, y0_t, sp.chan_ms, w, &mut c1);
                Self::sample_channel_slice(block, ry_t, sp.chan_ms, w, &mut c2);
                Self::sample_channel_slice(block, by_t, sp.chan_ms, w, &mut c3);
                Self::sample_channel_slice(block, y1_t, sp.chan_ms, w, &mut c4);
                for x in 0..w {
                    let idx0 = (y * w + x) * 3;
                    rgb[idx0..idx0 + 3].copy_from_slice(&sstv_ycrcb_to_rgb(c1[x], c2[x], c3[x]));
                    if y + 1 < sp.height {
                        let idx1 = ((y + 1) * w + x) * 3;
                        rgb[idx1..idx1 + 3]
                            .copy_from_slice(&sstv_ycrcb_to_rgb(c4[x], c2[x], c3[x]));
                    }
                }
            }
            SstvColorEncoding::Robot36Ycrcb => {
                let y_t = sp.sync_ms + sp.porch_ms;
                let sep_t = y_t + sp.chan_ms;
                let chr_t = sep_t + sp.sep_ms;
                Self::sample_channel_slice(block, y_t, sp.chan_ms, w, &mut c1);
                Self::sample_channel_slice(block, chr_t, sp.chroma_ms, w, &mut c2);

                // Measure 4.5 ms separator frequency (`1500 Hz` = R-Y even line, `2300 Hz` = B-Y odd line)
                let s0 = ((sep_t + 0.8) * 0.001 * SSTV_SR) as usize;
                let s1 = ((sep_t + 3.8) * 0.001 * SSTV_SR) as usize;
                let is_by = if s1 <= block.len() && s1 > s0 {
                    let avg_sep = block[s0..s1].iter().copied().sum::<f32>() / ((s1 - s0) as f32);
                    avg_sep > 1900.0
                } else {
                    (y & 1) != 0
                };

                if is_by {
                    robot36_by.copy_from_slice(&c2);
                } else {
                    robot36_ry.copy_from_slice(&c2);
                }

                for x in 0..w {
                    let idx = (y * w + x) * 3;
                    rgb[idx..idx + 3]
                        .copy_from_slice(&sstv_ycrcb_to_rgb(c1[x], robot36_ry[x], robot36_by[x]));
                }
            }
            SstvColorEncoding::Robot72Ycrcb => {
                let y_t = sp.sync_ms + sp.porch_ms;
                let ry_t = y_t + sp.chan_ms + sp.sep_ms;
                let by_t = ry_t + sp.chroma_ms + sp.sep_ms;
                Self::sample_channel_slice(block, y_t, sp.chan_ms, w, &mut c1);
                Self::sample_channel_slice(block, ry_t, sp.chroma_ms, w, &mut c2);
                Self::sample_channel_slice(block, by_t, sp.chroma_ms, w, &mut c3);
                for x in 0..w {
                    let idx = (y * w + x) * 3;
                    rgb[idx..idx + 3].copy_from_slice(&sstv_ycrcb_to_rgb(c1[x], c2[x], c3[x]));
                }
            }
            SstvColorEncoding::MonochromeBw => {
                let y_t = sp.sync_ms;
                Self::sample_channel_slice(block, y_t, sp.chan_ms, w, &mut c1);
                for x in 0..w {
                    let v = c1[x].round().clamp(0.0, 255.0) as u8;
                    let idx = (y * w + x) * 3;
                    rgb[idx] = v;
                    rgb[idx + 1] = v;
                    rgb[idx + 2] = v;
                }
            }
        }
    }

    /// Synthesizes a real `12 000 Hz` FM-modulated `OM7TEK` SMPTE color-bar SSTV signal
    /// (with VIS header) and decodes the complete image end-to-end through `process_12k`!
    pub fn run_self_test(
        &mut self,
        vfo_freq_hz: u64,
        now_utc_fn: &dyn Fn() -> String,
        tag_fn: &dyn Fn() -> String,
    ) {
        self.running = true;
        // Pick fast, authentic Robot 36 (`320x240`) when `Auto` is selected so full-frame synthesis + FM decode takes <12 ms in WASM,
        // or use whichever explicit mode (`Martin M1`, `Scottie S1`, `PD 120`, etc.) the user selected!
        let test_mode = match self.settings.mode_selection {
            SstvModeSelection::Auto => SstvMode::MartinM2,
            SstvModeSelection::Manual(m) => m,
        };
        let sp = test_mode.spec();
        let src_rgb = render_test_card_rgb(sp.width, sp.height, test_mode);
        let audio_12k = synthesize_sstv_audio_12k(test_mode, &src_rgb, true, 0.0, None);
        self.vis_state = VisSearchState::Idle;
        self.active_receiving = false;
        self.discrim.reset();
        self.process_12k(&audio_12k, vfo_freq_hz, now_utc_fn, tag_fn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_lossless_rgb24_png_with_metadata() {
        let card = render_test_card_rgb(320, 256, SstvMode::MartinM1);
        let png = encode_rgb24_png(320, 256, &card, "TekkSDR SSTV Martin M1 @ 14.230 MHz");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.windows(4).any(|w| w == b"IHDR"));
        assert!(png.windows(4).any(|w| w == b"tEXt"));
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert!(png.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]));
    }

    #[test]
    fn autodetects_vis_and_decodes_martin_scottie_robot_and_pd120_with_afc() {
        let utc_fn = || "2026-12-31 17:00:00".to_string();
        let tag_fn = || "17-00-00_31-12-2026".to_string();

        for (mode, cfo_hz, test_lines) in [
            (SstvMode::MartinM2, 24.0, 24usize),
            (SstvMode::ScottieS2, -18.0, 24usize),
            (SstvMode::Robot36, 15.0, 24usize),
            (SstvMode::Pd120, -22.0, 24usize),
            (SstvMode::Robot72, 0.0, 16usize),
        ] {
            let mut eng = SstvDecoderEngine::default();
            eng.set_running(true);
            eng.settings.mode_selection = SstvModeSelection::Auto;

            let sp = mode.spec();
            let orig = render_test_card_rgb(sp.width, sp.height, mode);
            let wav12 = synthesize_sstv_audio_12k(mode, &orig, true, cfo_hz, Some(test_lines));
            eng.process_12k(&wav12, 14_230_000, &utc_fn, &tag_fn);

            assert_eq!(
                eng.active_mode, mode,
                "VIS Auto failed to detect {mode:?} under {cfo_hz:+.1} Hz CFO"
            );
            assert_eq!(eng.last_vis_code, Some(sp.vis_code));
            assert!(
                eng.current_line >= test_lines - sp.lines_per_block,
                "expected >={} lines for {mode:?}, got {}",
                test_lines - sp.lines_per_block,
                eng.current_line
            );

            // Verify decoded color-bar RGB accuracy against ground-truth card on line 12!
            let check_y = 12;
            let row_bytes = sp.width * 3;
            let a = &orig[check_y * row_bytes..(check_y + 1) * row_bytes];
            let b = &eng.live_rgb[check_y * row_bytes..(check_y + 1) * row_bytes];
            let mean_abs_err: f32 = a
                .iter()
                .zip(b.iter())
                .map(|(&x, &y)| (x as f32 - y as f32).abs())
                .sum::<f32>()
                / (row_bytes as f32);
            assert!(
                mean_abs_err < 22.0,
                "pixel error too high for {mode:?}: MAE={mean_abs_err:.2}"
            );
        }
    }

    #[test]
    fn autodetects_mid_transmission_without_vis_via_free_run_sync() {
        let utc_fn = || "2026-12-31 17:05:00".to_string();
        let tag_fn = || "17-05-00_31-12-2026".to_string();

        let mut eng = SstvDecoderEngine::default();
        eng.set_running(true);
        eng.settings.mode_selection = SstvModeSelection::Auto;

        let mode = SstvMode::MartinM2;
        let sp = mode.spec();
        let orig = render_test_card_rgb(sp.width, sp.height, mode);
        // Synthesize WITHOUT VIS header (`include_vis = false`) to simulate tuning in mid-image!
        let wav12 = synthesize_sstv_audio_12k(mode, &orig, false, 0.0, Some(16));
        eng.process_12k(&wav12, 14_230_000, &utc_fn, &tag_fn);

        assert_eq!(eng.active_mode, mode);
        assert_eq!(eng.detection_badge, "Sync Auto");
        assert!(eng.current_line >= 10);
    }
}
