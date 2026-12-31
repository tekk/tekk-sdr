use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Mesh, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, Ui,
};
use serde::{Deserialize, Serialize};

use crate::colormaps::ColorMap;
use crate::dsp::demod::{DemodConfig, DemodMode};
use crate::dsp::fft::FftWindow;
use crate::dsp::rds::RdsSnapshot;
use crate::freq_manager::{BandPlanRegion, FrequencyBookmark};
use crate::theme::{self, AXIS_LEFT_GUTTER};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplaySettings {
    pub show_waterfall: bool,
    pub spectrum_ratio: f32,
    pub fft_rate_fps: u32,
    pub fft_size: usize,
    pub fft_window: FftWindow,
    pub fft_min_db: f32,
    pub fft_max_db: f32,
    pub fft_smoothing: f32,
    pub peak_hold: bool,
    pub dc_spike_removal: bool,
    pub colormap: ColorMap,
    pub zoom: f32,
    pub zoom_center_norm: f32,
    pub lock_center_tuning: bool,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            show_waterfall: true,
            spectrum_ratio: 0.42,
            fft_rate_fps: 60,
            fft_size: 8192,
            fft_window: FftWindow::BlackmanHarris,
            fft_min_db: -90.0,
            fft_max_db: -10.0,
            fft_smoothing: 0.58,
            peak_hold: false,
            dc_spike_removal: true,
            colormap: ColorMap::Classic,
            zoom: 1.0,
            zoom_center_norm: 0.5,
            lock_center_tuning: false,
        }
    }
}

impl DisplaySettings {
    /// Computes normalized `[u0, u1]` (`0.0 .. 1.0`) of the full baseband FFT visible under current zoom.
    pub fn visible_uv_range(&self) -> (f32, f32) {
        let z = self.zoom.clamp(1.0, 32.0);
        let half_span = 0.5 / z;
        let center = self.zoom_center_norm.clamp(half_span, 1.0 - half_span);
        ((center - half_span).clamp(0.0, 1.0), (center + half_span).clamp(0.0, 1.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragMode {
    None,
    VfoCenter,
    PassbandLeft,
    PassbandRight,
    PanSpectrum,
}

pub struct SpectrumInteractionState {
    drag_mode: DragMode,
    pan_accum_hz: f64,
    active_popped_bookmark: Option<(u64, String)>,
}

impl Default for SpectrumInteractionState {
    fn default() -> Self {
        Self {
            drag_mode: DragMode::None,
            pan_accum_hz: 0.0,
            active_popped_bookmark: None,
        }
    }
}

#[derive(Debug, Clone)]
struct BookmarkFlagLayout {
    bm_index: usize,
    frequency_hz: u64,
    name: String,
    bx: f32,
    base_rect: Rect,
    full_w: f32,
    overlaps_any: bool,
}

impl BookmarkFlagLayout {
    fn key(&self) -> (u64, String) {
        (self.frequency_hz, self.name.clone())
    }

    fn active_rect(&self, plot_rect: Rect, pop_dy: f32) -> Rect {
        let min_x = plot_rect.left() + 2.0;
        let max_x = (plot_rect.right() - self.full_w - 2.0).max(min_x);
        let x = (self.bx - self.full_w * 0.5).clamp(min_x, max_x);
        let y = if self.overlaps_any {
            self.base_rect.top() + pop_dy
        } else {
            self.base_rect.top()
        };
        Rect::from_min_size(Pos2::new(x, y), egui::vec2(self.full_w, self.base_rect.height()))
    }
}

/// Computes horizontal overlap flags and selects which visible spectrum bookmark (if any)
/// should be highlighted (and popped down when overlapping) for the given cursor position.
fn select_hovered_bookmark_flag(
    flags: &[BookmarkFlagLayout],
    plot_rect: Rect,
    pointer_pos: Option<Pos2>,
    cursor_hz: f64,
    prev_popped: &Option<(u64, String)>,
    pop_dy: f32,
) -> Option<usize> {
    let pos = pointer_pos?;
    if !plot_rect.contains(pos) || flags.is_empty() {
        return None;
    }

    let base_top = plot_rect.top() + 4.0;
    let tag_h = 17.0;
    let top_row_bottom = base_top + tag_h;
    let max_hover_y = base_top + pop_dy + tag_h + 6.0;
    if pos.y < plot_rect.top() || pos.y > max_hover_y {
        return None;
    }

    // 1. If the user moved the pointer down into the popped-down row onto an already popped label,
    //    keep that popped label locked so they can click anywhere on its expanded pill cleanly.
    if pos.y > top_row_bottom + 2.0 {
        if let Some(ref prev_key) = prev_popped {
            if let Some((idx, fl)) = flags
                .iter()
                .enumerate()
                .find(|(_, f)| f.overlaps_any && &f.key() == prev_key)
            {
                let popped_r = fl.active_rect(plot_rect, pop_dy);
                if popped_r.expand(4.0).contains(pos) {
                    return Some(idx);
                }
            }
        }
    }

    // 2. Top-strip & proximity detection ("ked hovernem blizko napisu znacky pamate"):
    let prox_x = 18.0;
    let prox_y_bottom = top_row_bottom + 14.0;
    if pos.y <= prox_y_bottom {
        // Collect bookmarks horizontally near the cursor (either near their pill or frequency stem)
        let near_indices: Vec<usize> = flags
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                (pos.x >= f.base_rect.left() - prox_x && pos.x <= f.base_rect.right() + prox_x)
                    || (pos.x - f.bx).abs() <= prox_x
            })
            .map(|(i, _)| i)
            .collect();

        if !near_indices.is_empty() {
            let any_overlapping = near_indices.iter().any(|&i| flags[i].overlaps_any);
            if any_overlapping || near_indices.len() > 1 {
                // Pick the bookmark closest to the cursor's frequency
                return near_indices.into_iter().min_by(|&a, &b| {
                    let da = (flags[a].frequency_hz as f64 - cursor_hz).abs();
                    let db = (flags[b].frequency_hz as f64 - cursor_hz).abs();
                    da.total_cmp(&db)
                        .then_with(|| (flags[a].bx - pos.x).abs().total_cmp(&(flags[b].bx - pos.x).abs()))
                });
            }

            // Single isolated bookmark: highlight when hovering on/very close to its pill
            let only = near_indices[0];
            if flags[only]
                .base_rect
                .expand2(egui::vec2(6.0, 5.0))
                .contains(pos)
            {
                return Some(only);
            }
        }
    }

    None
}

pub struct SpectrumActions {
    pub new_vfo_freq_hz: Option<u64>,
    pub new_center_freq_hz: Option<u64>,
    pub new_bandwidth_hz: Option<f32>,
    pub apply_bookmark: Option<FrequencyBookmark>,
}

#[allow(clippy::too_many_arguments)]
pub fn show_spectrum(
    ui: &mut Ui,
    rect: Rect,
    state: &mut SpectrumInteractionState,
    display: &mut DisplaySettings,
    center_freq_hz: u64,
    vfo_freq_hz: u64,
    sample_rate_hz: u32,
    demod_cfg: &DemodConfig,
    power_db: &[f32],
    peak_db: &[f32],
    bookmarks: &[FrequencyBookmark],
    show_bookmarks: bool,
    show_band_plan: bool,
    band_plan_region: BandPlanRegion,
    rds: Option<&RdsSnapshot>,
    is_mobile: bool,
) -> SpectrumActions {
    let mut actions = SpectrumActions {
        new_vfo_freq_hz: None,
        new_center_freq_hz: None,
        new_bandwidth_hz: None,
        apply_bookmark: None,
    };

    if rect.width() < (AXIS_LEFT_GUTTER + 36.0) || rect.height() < 44.0 {
        return actions;
    }

    let compact_h = rect.height() < 165.0;
    let ruler_h = if compact_h { 18.0 } else { 22.0 };
    let band_h = if show_band_plan && rect.height() > 95.0 {
        if compact_h { 12.0 } else { 15.0 }
    } else {
        0.0
    };

    let gutter_rect = Rect::from_min_max(
        rect.min,
        Pos2::new(rect.left() + AXIS_LEFT_GUTTER, rect.bottom()),
    );
    let plot_rect = Rect::from_min_max(
        Pos2::new(gutter_rect.right(), rect.top()),
        Pos2::new(rect.right(), (rect.bottom() - ruler_h - band_h).max(rect.top() + 20.0)),
    );
    let band_rect = Rect::from_min_max(
        Pos2::new(plot_rect.left(), plot_rect.bottom()),
        Pos2::new(plot_rect.right(), plot_rect.bottom() + band_h),
    );
    let ruler_rect = Rect::from_min_max(
        Pos2::new(plot_rect.left(), band_rect.bottom()),
        Pos2::new(plot_rect.right(), rect.bottom()),
    );

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, theme::BG_CANVAS);

    let sr = sample_rate_hz.max(8_000) as f64;
    let full_start_hz = center_freq_hz as f64 - 0.5 * sr;
    let (u0, u1) = display.visible_uv_range();
    let vis_start_hz = full_start_hz + (u0 as f64) * sr;
    let vis_end_hz = full_start_hz + (u1 as f64) * sr;
    let vis_span_hz = (vis_end_hz - vis_start_hz).max(100.0);

    let hz_to_x = |hz: f64| -> f32 {
        plot_rect.left() + (((hz - vis_start_hz) / vis_span_hz) as f32) * plot_rect.width()
    };
    let x_to_hz = |x: f32| -> f64 {
        let frac = ((x - plot_rect.left()) / plot_rect.width()).clamp(0.0, 1.0) as f64;
        vis_start_hz + frac * vis_span_hz
    };

    let min_db = display.fft_min_db.min(display.fft_max_db - 5.0);
    let max_db = display.fft_max_db.max(min_db + 5.0);
    let db_span = (max_db - min_db).max(1.0);
    let db_to_y = |db: f32| -> f32 {
        let norm = ((db - min_db) / db_span).clamp(0.0, 1.0);
        plot_rect.bottom() - norm * plot_rect.height()
    };

    // 1. Horizontal dBFS Grid & Left Gutter Labels
    let db_step = if db_span > 95.0 {
        20.0
    } else if db_span > 45.0 {
        10.0
    } else {
        5.0
    };
    let first_db = (min_db / db_step).ceil() * db_step;
    let mut cur_db = first_db;
    while cur_db <= max_db + 0.01 {
        let y = db_to_y(cur_db);
        painter.line_segment(
            [Pos2::new(plot_rect.left(), y), Pos2::new(plot_rect.right(), y)],
            Stroke::new(1.0, theme::GRID_MAJOR),
        );
        if y > plot_rect.top() + 8.0 && y < plot_rect.bottom() - 6.0 {
            painter.text(
                Pos2::new(gutter_rect.right() - 6.0, y),
                Align2::RIGHT_CENTER,
                format!("{cur_db:.0}"),
                FontId::new(10.5, FontFamily::Monospace),
                theme::TEXT_MUTED,
            );
        }
        cur_db += db_step;
    }

    // 2. Vertical Frequency Grid & Bottom Frequency Ruler
    let major_hz = choose_nice_freq_step(vis_span_hz, (plot_rect.width() / 105.0).max(3.0) as usize);
    let minor_hz = major_hz / 5.0;
    if minor_hz >= 10.0 {
        let mut f = (vis_start_hz / minor_hz).ceil() * minor_hz;
        while f <= vis_end_hz {
            let x = hz_to_x(f);
            painter.line_segment(
                [Pos2::new(x, plot_rect.top()), Pos2::new(x, plot_rect.bottom())],
                Stroke::new(1.0, theme::GRID_MINOR),
            );
            f += minor_hz;
        }
    }

    painter.rect_filled(
        ruler_rect,
        CornerRadius::ZERO,
        Color32::from_rgb(16, 18, 22),
    );
    let mut f_maj = (vis_start_hz / major_hz).ceil() * major_hz;
    while f_maj <= vis_end_hz {
        let x = hz_to_x(f_maj);
        painter.line_segment(
            [Pos2::new(x, plot_rect.top()), Pos2::new(x, plot_rect.bottom())],
            Stroke::new(1.0, theme::GRID_MAJOR),
        );
        painter.line_segment(
            [Pos2::new(x, ruler_rect.top()), Pos2::new(x, ruler_rect.top() + 5.0)],
            Stroke::new(1.0, theme::TEXT_MUTED),
        );
        if x > ruler_rect.left() + 28.0 && x < ruler_rect.right() - 28.0 {
            painter.text(
                Pos2::new(x, ruler_rect.center().y + 2.0),
                Align2::CENTER_CENTER,
                format_ruler_freq(f_maj, major_hz),
                FontId::new(10.5, FontFamily::Monospace),
                theme::TEXT_PRIMARY,
            );
        }
        f_maj += major_hz;
    }

    // 3. Regional ITU Band Plan Strip (SDR++ style)
    if show_band_plan && band_rect.height() > 2.0 {
        let clip_band = painter.with_clip_rect(band_rect);
        clip_band.rect_filled(band_rect, CornerRadius::ZERO, Color32::from_rgb(13, 15, 19));
        for alloc in band_plan_region.allocations() {
            if (alloc.end_hz as f64) < vis_start_hz || (alloc.start_hz as f64) > vis_end_hz {
                continue;
            }
            let x0 = hz_to_x(alloc.start_hz as f64).max(band_rect.left());
            let x1 = hz_to_x(alloc.end_hz as f64).min(band_rect.right());
            if x1 - x0 < 2.0 {
                continue;
            }
            let base = alloc.category.color();
            let fill = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 65);
            let r = Rect::from_min_max(
                Pos2::new(x0, band_rect.top() + 1.0),
                Pos2::new(x1, band_rect.bottom() - 1.0),
            );
            clip_band.rect(
                r,
                CornerRadius::same(1),
                fill,
                Stroke::new(1.0, base),
                StrokeKind::Inside,
            );
            if r.width() > 48.0 {
                clip_band.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    alloc.name,
                    FontId::new(9.5, FontFamily::Proportional),
                    Color32::WHITE,
                );
            }
        }
    }

    // 4. Clipped Spectrum Trace + Area Fill + Peak Hold
    let clip_plot = painter.with_clip_rect(plot_rect);
    if !power_db.is_empty() {
        let n = power_db.len();
        let cols = (plot_rect.width().round() as usize).clamp(64, 2048);
        let mut pts = Vec::with_capacity(cols);
        let mut peak_pts = Vec::with_capacity(if display.peak_hold { cols } else { 0 });

        for col in 0..cols {
            let t0 = u0 + (col as f32 / cols as f32) * (u1 - u0);
            let t1 = u0 + ((col + 1) as f32 / cols as f32) * (u1 - u0);
            let b0 = ((t0 * n as f32).floor() as usize).min(n - 1);
            let b1 = ((t1 * n as f32).ceil() as usize).clamp(b0 + 1, n);

            let mut max_v = -200.0f32;
            for &v in &power_db[b0..b1] {
                if v > max_v {
                    max_v = v;
                }
            }
            let x = plot_rect.left() + (col as f32 / (cols - 1).max(1) as f32) * plot_rect.width();
            let y = db_to_y(max_v);
            pts.push(Pos2::new(x, y));

            if display.peak_hold && peak_db.len() == n {
                let mut pk = -200.0f32;
                for &v in &peak_db[b0..b1] {
                    if v > pk {
                        pk = v;
                    }
                }
                peak_pts.push(Pos2::new(x, db_to_y(pk)));
            }
        }

        // Translucent vertical gradient mesh under FFT trace
        if pts.len() >= 2 {
            let mut mesh = Mesh::default();
            let bottom_y = plot_rect.bottom();
            let top_col = theme::FFT_FILL;
            let bot_col = Color32::from_rgba_premultiplied(8, 25, 45, 18);

            for (i, &p) in pts.iter().enumerate() {
                mesh.colored_vertex(p, top_col);
                mesh.colored_vertex(Pos2::new(p.x, bottom_y), bot_col);
                if i > 0 {
                    let base = ((i - 1) * 2) as u32;
                    mesh.add_triangle(base, base + 1, base + 2);
                    mesh.add_triangle(base + 1, base + 3, base + 2);
                }
            }
            clip_plot.add(Shape::mesh(mesh));
            clip_plot.add(Shape::line(pts, Stroke::new(1.35, theme::ACCENT_CYAN)));
        }

        if display.peak_hold && peak_pts.len() >= 2 {
            clip_plot.add(Shape::line(
                peak_pts,
                Stroke::new(1.0, theme::PEAK_HOLD_COLOR),
            ));
        }
    }

    // Center LO dashed marker
    let lo_x = hz_to_x(center_freq_hz as f64);
    if lo_x >= plot_rect.left() && lo_x <= plot_rect.right() {
        clip_plot.line_segment(
            [Pos2::new(lo_x, plot_rect.top()), Pos2::new(lo_x, plot_rect.bottom())],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(150, 165, 185, 45)),
        );
    }

    // 5. VFO Passband Overlay (drawn before bookmark tags so bookmark labels stay crisp on top)
    let (lo_edge_hz, hi_edge_hz) = demod_cfg.mode.passband_edges_hz(demod_cfg.bandwidth_hz);
    let vfo_f = vfo_freq_hz as f64;
    let vfo_x = hz_to_x(vfo_f);
    let pb_x0 = hz_to_x(vfo_f + lo_edge_hz as f64);
    let pb_x1 = hz_to_x(vfo_f + hi_edge_hz as f64);

    if pb_x1 >= plot_rect.left() && pb_x0 <= plot_rect.right() {
        let pb_rect = Rect::from_min_max(
            Pos2::new(pb_x0.max(plot_rect.left()), plot_rect.top()),
            Pos2::new(pb_x1.min(plot_rect.right()), plot_rect.bottom()),
        );
        clip_plot.rect_filled(pb_rect, CornerRadius::ZERO, theme::PASSBAND_FILL);
        clip_plot.line_segment(
            [Pos2::new(pb_x0, plot_rect.top()), Pos2::new(pb_x0, plot_rect.bottom())],
            Stroke::new(1.0, theme::PASSBAND_BORDER),
        );
        clip_plot.line_segment(
            [Pos2::new(pb_x1, plot_rect.top()), Pos2::new(pb_x1, plot_rect.bottom())],
            Stroke::new(1.0, theme::PASSBAND_BORDER),
        );
    }
    if vfo_x >= plot_rect.left() && vfo_x <= plot_rect.right() {
        clip_plot.line_segment(
            [Pos2::new(vfo_x, plot_rect.top()), Pos2::new(vfo_x, plot_rect.bottom())],
            Stroke::new(1.6, theme::VFO_NEEDLE),
        );
    }

    // 6. Bookmarks Layout Computation (hover proximity, overlap pop-down, highlight & click-to-apply)
    let tag_h = 17.0f32;
    let pop_dy = tag_h + 5.0; // Pops down slightly more than 1x label height so full text is readable
    let flag_font = FontId::new(10.5, FontFamily::Proportional);
    let mut flag_layouts: Vec<BookmarkFlagLayout> = Vec::new();

    if show_bookmarks && plot_rect.width() >= 48.0 {
        let max_allowed_w =
            (plot_rect.width() - 6.0).clamp(24.0, if is_mobile { 108.0 } else { 144.0 });
        let min_allowed_w = (36.0f32).min(max_allowed_w);
        let full_max_w = (plot_rect.width() - 6.0).max(min_allowed_w);

        for (bm_index, bm) in bookmarks.iter().enumerate() {
            let bf = bm.frequency_hz as f64;
            if bf < vis_start_hz || bf > vis_end_hz {
                continue;
            }
            let bx = hz_to_x(bf);
            let text_galley =
                clip_plot.layout_no_wrap(bm.name.clone(), flag_font.clone(), Color32::WHITE);
            let natural_w = text_galley.size().x + 12.0;
            let base_w = natural_w.clamp(min_allowed_w, max_allowed_w);
            let full_w = (natural_w + 4.0).clamp(base_w, full_max_w);

            let min_tag_x = plot_rect.left() + 2.0;
            let max_tag_x = (plot_rect.right() - base_w - 2.0).max(min_tag_x);
            let tag_x = (bx - base_w * 0.5).clamp(min_tag_x, max_tag_x);
            let base_rect = Rect::from_min_size(
                Pos2::new(tag_x, plot_rect.top() + 4.0),
                egui::vec2(base_w, tag_h),
            );

            flag_layouts.push(BookmarkFlagLayout {
                bm_index,
                frequency_hz: bm.frequency_hz,
                name: bm.name.clone(),
                bx,
                base_rect,
                full_w,
                overlaps_any: false,
            });
        }

        for i in 0..flag_layouts.len() {
            for j in (i + 1)..flag_layouts.len() {
                let a = flag_layouts[i].base_rect;
                let b = flag_layouts[j].base_rect;
                if a.left() <= b.right() + 2.0 && b.left() <= a.right() + 2.0 {
                    flag_layouts[i].overlaps_any = true;
                    flag_layouts[j].overlaps_any = true;
                }
            }
        }
    }

    // Register base spectrum plot interaction BEFORE bookmark interaction so bookmark clicks take priority!
    let resp = ui.interact(
        plot_rect,
        ui.scope_id().with("spectrum_plot_interact"),
        Sense::click_and_drag(),
    );

    let raw_pointer_pos = ui
        .ctx()
        .pointer_hover_pos()
        .or_else(|| resp.hover_pos())
        .or_else(|| resp.interact_pointer_pos());

    let hovered_flag_idx = if state.drag_mode == DragMode::None {
        let cur_hz = raw_pointer_pos.map(|p| x_to_hz(p.x)).unwrap_or(0.0);
        select_hovered_bookmark_flag(
            &flag_layouts,
            plot_rect,
            raw_pointer_pos,
            cur_hz,
            &state.active_popped_bookmark,
            pop_dy,
        )
    } else {
        None
    };

    state.active_popped_bookmark = hovered_flag_idx.and_then(|idx| {
        let fl = &flag_layouts[idx];
        if fl.overlaps_any {
            Some(fl.key())
        } else {
            None
        }
    });

    // Draw all non-hovered bookmarks first in the top strip
    for (idx, fl) in flag_layouts.iter().enumerate() {
        if Some(idx) == hovered_flag_idx {
            continue;
        }
        clip_plot.line_segment(
            [
                Pos2::new(fl.bx, fl.base_rect.bottom()),
                Pos2::new(fl.bx, plot_rect.bottom()),
            ],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 194, 66, 88)),
        );
        clip_plot.rect(
            fl.base_rect,
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(42, 34, 13, 232),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(228, 178, 56, 200)),
            StrokeKind::Inside,
        );

        let bm = &bookmarks[fl.bm_index];
        let max_w = (fl.base_rect.width() - 8.0).max(8.0);
        let full_g = clip_plot.layout_no_wrap(
            bm.name.clone(),
            flag_font.clone(),
            Color32::from_rgb(250, 224, 150),
        );
        let display_name = if full_g.size().x <= max_w {
            bm.name.clone()
        } else {
            let max_chars = ((max_w / 6.0).floor() as usize).max(3);
            let mut s: String = bm.name.chars().take(max_chars.saturating_sub(1)).collect();
            s.push('…');
            s
        };
        clip_plot.text(
            fl.base_rect.center(),
            Align2::CENTER_CENTER,
            display_name,
            flag_font.clone(),
            Color32::from_rgb(250, 224, 150),
        );
    }

    // Interact with the active/hovered bookmark AFTER `spectrum_plot_interact` so clicks land reliably
    let mut bookmark_clicked = false;
    let mut bookmark_hovered = false;
    let mut active_popped_flag_rect: Option<Rect> = None;

    if let Some(idx) = hovered_flag_idx {
        let fl = &flag_layouts[idx];
        let act_rect = fl.active_rect(plot_rect, pop_dy);
        if fl.overlaps_any {
            active_popped_flag_rect = Some(act_rect);
        }

        // Union hit target covers both the active (possibly popped-down) pill and the cursor's top-strip proximity
        // so clicking immediately upon hover OR clicking directly on the popped-down pill both apply the bookmark!
        let top_hit_rect = Rect::from_min_max(
            Pos2::new(
                act_rect.left().min(fl.base_rect.left()) - 8.0,
                plot_rect.top(),
            ),
            Pos2::new(
                act_rect.right().max(fl.base_rect.right()) + 8.0,
                act_rect.bottom() + 2.0,
            ),
        );
        let hit_resp = ui.interact(
            top_hit_rect,
            ui.scope_id()
                .with(("bm_flag_active", fl.frequency_hz, &fl.name)),
            Sense::click(),
        );
        bookmark_hovered = true;
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        if hit_resp.clicked() || (resp.clicked() && raw_pointer_pos.map(|p| top_hit_rect.contains(p)).unwrap_or(false)) {
            actions.apply_bookmark = Some(bookmarks[fl.bm_index].clone());
            bookmark_clicked = true;
        }
    }

    // 6b. Live WFM RDS HUD Overlay (visible even when mobile sidebar is closed!)
    if demod_cfg.mode == DemodMode::Wfm {
        if let Some(rds_snap) = rds {
            if rds_snap.has_any_data() && plot_rect.width() >= 140.0 && plot_rect.height() >= 48.0 {
                let active_ps = rds_snap.display_ps().trim();
                let ps_str = if active_ps.is_empty() {
                    "RDS"
                } else {
                    active_ps
                };
                let mut hud_text = format!("● {ps_str}");
                if let Some(pi_hex) = rds_snap.pi_hex() {
                    hud_text.push_str(&format!(" [{pi_hex}]"));
                }
                if !rds_snap.pty_label.is_empty() && plot_rect.width() > 340.0 {
                    hud_text.push_str(&format!(" | {}", rds_snap.pty_label));
                }
                if rds_snap.tp {
                    hud_text.push_str(" | TP");
                }
                if rds_snap.ta {
                    hud_text.push_str(" | TA");
                }
                if !rds_snap.radiotext.is_empty() && plot_rect.width() > 260.0 {
                    let max_rt_chars = (((plot_rect.width() * 0.55) / 6.5) as usize).clamp(12, 64);
                    let rt_clean: String = if rds_snap.radiotext.chars().count() > max_rt_chars {
                        let mut s: String = rds_snap
                            .radiotext
                            .chars()
                            .take(max_rt_chars.saturating_sub(3))
                            .collect();
                        s.push_str("...");
                        s
                    } else {
                        rds_snap.radiotext.clone()
                    };
                    hud_text.push_str(&format!(" - {rt_clean}"));
                }

                let hud_font = FontId::new(if is_mobile { 10.5 } else { 11.0 }, FontFamily::Monospace);
                let galley = clip_plot.layout_no_wrap(hud_text, hud_font, theme::TEXT_PRIMARY);
                let hud_w = (galley.size().x + 14.0).min(plot_rect.width() - 12.0).max(40.0);
                let hud_y = if show_bookmarks {
                    plot_rect.top() + 24.0
                } else {
                    plot_rect.top() + 6.0
                };
                let hud_rect = Rect::from_min_size(
                    Pos2::new((plot_rect.right() - hud_w - 6.0).max(plot_rect.left() + 4.0), hud_y),
                    egui::vec2(hud_w, 20.0),
                );
                clip_plot.rect(
                    hud_rect,
                    CornerRadius::same(3),
                    Color32::from_rgba_unmultiplied(14, 24, 34, 228),
                    Stroke::new(1.0, theme::ACCENT_CYAN),
                    StrokeKind::Inside,
                );
                clip_plot.galley(
                    Pos2::new(hud_rect.left() + 7.0, hud_rect.center().y - galley.size().y * 0.5),
                    galley,
                    theme::ACCENT_CYAN,
                );
            }
        }
    }

    let hover_pos = resp.hover_pos().or_else(|| resp.interact_pointer_pos());
    let edge_grab_px = if is_mobile { 14.0 } else { 6.0 };
    let center_grab_px = if is_mobile { 16.0 } else { 8.0 };

    let near_left_edge = !bookmark_hovered
        && hover_pos
            .map(|p| (p.x - pb_x0).abs() <= edge_grab_px && demod_cfg.mode != DemodMode::Usb)
            .unwrap_or(false);
    let near_right_edge = !bookmark_hovered
        && hover_pos
            .map(|p| (p.x - pb_x1).abs() <= edge_grab_px && demod_cfg.mode != DemodMode::Lsb)
            .unwrap_or(false);
    let near_vfo_center = !bookmark_hovered
        && hover_pos
            .map(|p| (p.x - vfo_x).abs() <= center_grab_px || (p.x >= pb_x0 && p.x <= pb_x1))
            .unwrap_or(false);

    if state.drag_mode == DragMode::None && !bookmark_hovered {
        if near_left_edge || near_right_edge {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        } else if near_vfo_center && resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
    }

    if resp.drag_started() && !bookmark_clicked && !bookmark_hovered {
        state.pan_accum_hz = 0.0;
        if near_left_edge {
            state.drag_mode = DragMode::PassbandLeft;
        } else if near_right_edge {
            state.drag_mode = DragMode::PassbandRight;
        } else if near_vfo_center {
            state.drag_mode = DragMode::VfoCenter;
        } else {
            state.drag_mode = DragMode::PanSpectrum;
        }
    }

    if resp.dragged() {
        let delta_x = resp.drag_delta().x;
        let hz_per_px = vis_span_hz / (plot_rect.width() as f64);

        match state.drag_mode {
            DragMode::VfoCenter => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                if let Some(pos) = resp.interact_pointer_pos() {
                    let raw_hz = x_to_hz(pos.x).max(10_000.0);
                    let shift_held = ui.input(|i| i.modifiers.shift);
                    let snapped = if !shift_held && demod_cfg.snap_interval_hz > 1 {
                        let s = demod_cfg.snap_interval_hz as f64;
                        (raw_hz / s).round() * s
                    } else {
                        raw_hz
                    };
                    actions.new_vfo_freq_hz = Some(snapped.round() as u64);
                }
            }
            DragMode::PassbandLeft | DragMode::PassbandRight => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                if let Some(pos) = resp.interact_pointer_pos() {
                    let cursor_hz = x_to_hz(pos.x);
                    let dist = (cursor_hz - vfo_f).abs() as f32;
                    let (min_bw, max_bw) = demod_cfg.mode.bandwidth_limits_hz();
                    let new_bw = match demod_cfg.mode {
                        DemodMode::Usb | DemodMode::Lsb => dist.clamp(min_bw, max_bw),
                        _ => (dist * 2.0).clamp(min_bw, max_bw),
                    };
                    actions.new_bandwidth_hz = Some(new_bw);
                }
            }
            DragMode::PanSpectrum => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                if display.zoom > 1.01 {
                    let norm_shift = (-delta_x / plot_rect.width()) / display.zoom;
                    let half = 0.5 / display.zoom;
                    display.zoom_center_norm =
                        (display.zoom_center_norm + norm_shift).clamp(half, 1.0 - half);
                } else {
                    state.pan_accum_hz -= (delta_x as f64) * hz_per_px;
                    let step = 1_000.0;
                    if state.pan_accum_hz.abs() >= step {
                        let delta_hz = (state.pan_accum_hz / step).trunc() * step;
                        state.pan_accum_hz -= delta_hz;
                        let next_c = (center_freq_hz as i64 + delta_hz as i64).max(100_000) as u64;
                        actions.new_center_freq_hz = Some(next_c);
                    }
                }
            }
            DragMode::None => {}
        }
    }

    if resp.drag_stopped() {
        state.drag_mode = DragMode::None;
    }

    // Single click on spectrum jumps VFO cleanly (matching SDR++ click-to-tune!)
    if resp.clicked() && !bookmark_clicked && !bookmark_hovered {
        if let Some(pos) = resp.interact_pointer_pos() {
            let raw_hz = x_to_hz(pos.x).max(10_000.0);
            let shift_held = ui.input(|i| i.modifiers.shift);
            let snapped = if !shift_held && demod_cfg.snap_interval_hz > 1 {
                let s = demod_cfg.snap_interval_hz as f64;
                (raw_hz / s).round() * s
            } else {
                raw_hz
            };
            actions.new_vfo_freq_hz = Some(snapped.round() as u64);
        }
    }

    // Two-finger touch pinch-to-zoom & Mouse wheel zoom / VFO step
    let pinch_zoom = ui.input(|i| i.zoom_delta());
    if (pinch_zoom - 1.0).abs() > 0.004 && (resp.hovered() || hover_pos.map(|p| plot_rect.contains(p)).unwrap_or(false)) {
        let anchor_norm = hover_pos
            .map(|pos| u0 + ((pos.x - plot_rect.left()) / plot_rect.width()).clamp(0.0, 1.0) * (u1 - u0))
            .unwrap_or(display.zoom_center_norm);
        let new_zoom = (display.zoom * pinch_zoom).clamp(1.0, 32.0);
        display.zoom = new_zoom;
        let half = 0.5 / new_zoom;
        display.zoom_center_norm = anchor_norm.clamp(half, 1.0 - half);
    }

    // Mouse wheel: Ctrl+Wheel (or wheel outside passband) zooms spectrum around cursor;
    // Wheel inside VFO passband steps VFO frequency by snap interval!
    if resp.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 1.0 {
            let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
            if !ctrl && near_vfo_center {
                let step = demod_cfg.snap_interval_hz.max(100);
                if scroll_y > 0.0 {
                    actions.new_vfo_freq_hz = Some(vfo_freq_hz.saturating_add(step));
                } else {
                    actions.new_vfo_freq_hz = Some(vfo_freq_hz.saturating_sub(step));
                }
            } else if let Some(pos) = hover_pos {
                let cursor_norm = u0 + ((pos.x - plot_rect.left()) / plot_rect.width()) * (u1 - u0);
                let factor = if scroll_y > 0.0 { 1.22 } else { 1.0 / 1.22 };
                let new_zoom = (display.zoom * factor).clamp(1.0, 32.0);
                display.zoom = new_zoom;
                let half = 0.5 / new_zoom;
                display.zoom_center_norm = cursor_norm.clamp(half, 1.0 - half);
            }
        }
    }

    // 7. Live Cursor Crosshair & Frequency/dBFS Readout Overlay (desktop hover only so mobile taps don't linger)
    if !is_mobile {
        if let Some(pos) = raw_pointer_pos {
            if plot_rect.contains(pos) {
                let cur_hz = x_to_hz(pos.x).max(0.0);
                let cur_db = min_db + (1.0 - (pos.y - plot_rect.top()) / plot_rect.height()) * db_span;

                clip_plot.line_segment(
                    [Pos2::new(pos.x, plot_rect.top()), Pos2::new(pos.x, plot_rect.bottom())],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(200, 215, 230, 45)),
                );
                clip_plot.line_segment(
                    [Pos2::new(plot_rect.left(), pos.y), Pos2::new(plot_rect.right(), pos.y)],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(200, 215, 230, 45)),
                );

                if plot_rect.width() >= 220.0 {
                    let info_str = format!("{:.6} MHz  |  {:.1} dBFS", cur_hz / 1_000_000.0, cur_db);
                    let default_badge_y = plot_rect.top() + 24.0;
                    let mut badge = Rect::from_min_size(
                        Pos2::new(plot_rect.left() + 8.0, default_badge_y),
                        egui::vec2(195.0, 18.0),
                    );
                    if let Some(pop_r) = active_popped_flag_rect {
                        if badge.intersects(pop_r.expand(4.0)) {
                            badge = badge.translate(egui::vec2(0.0, pop_r.height() + 6.0));
                        }
                    }
                    clip_plot.rect(
                        badge,
                        CornerRadius::same(2),
                        Color32::from_rgba_unmultiplied(15, 18, 23, 210),
                        Stroke::new(1.0, theme::BORDER_SUBTLE),
                        StrokeKind::Inside,
                    );
                    clip_plot.text(
                        badge.center(),
                        Align2::CENTER_CENTER,
                        info_str,
                        FontId::new(10.5, FontFamily::Monospace),
                        theme::TEXT_PRIMARY,
                    );
                }
            }
        }
    }

    // 8. Foreground Highlighted / Popped-Down Active Bookmark Pill (drawn on top so overlapping text is 100% readable)
    if let Some(idx) = hovered_flag_idx {
        let fl = &flag_layouts[idx];
        let bm = &bookmarks[fl.bm_index];
        let act_rect = fl.active_rect(plot_rect, pop_dy);

        // Highlighted vertical frequency stem from top anchor all the way through the spectrum
        clip_plot.line_segment(
            [
                Pos2::new(fl.bx, plot_rect.top() + 2.0),
                Pos2::new(fl.bx, plot_rect.bottom()),
            ],
            Stroke::new(1.6, Color32::from_rgba_unmultiplied(255, 216, 96, 225)),
        );
        if fl.overlaps_any {
            // Subtle anchor dot at the original top-strip position showing exact frequency attachment
            clip_plot.circle_filled(
                Pos2::new(fl.bx, plot_rect.top() + 5.0),
                2.4,
                Color32::from_rgb(255, 216, 96),
            );
        }

        clip_plot.rect(
            act_rect,
            CornerRadius::same(3),
            Color32::from_rgb(86, 65, 16),
            Stroke::new(1.6, Color32::from_rgb(255, 216, 96)),
            StrokeKind::Inside,
        );

        let max_w = (act_rect.width() - 8.0).max(12.0);
        let full_g = clip_plot.layout_no_wrap(
            bm.name.clone(),
            flag_font.clone(),
            Color32::from_rgb(255, 250, 228),
        );
        let display_name = if full_g.size().x <= max_w {
            bm.name.clone()
        } else {
            let max_chars = ((max_w / 6.0).floor() as usize).max(3);
            let mut s: String = bm.name.chars().take(max_chars.saturating_sub(1)).collect();
            s.push('…');
            s
        };
        clip_plot.text(
            act_rect.center(),
            Align2::CENTER_CENTER,
            display_name,
            flag_font,
            Color32::from_rgb(255, 250, 228),
        );
    }

    ui.painter().rect_stroke(
        plot_rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, theme::BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    actions
}

fn choose_nice_freq_step(span_hz: f64, target_ticks: usize) -> f64 {
    let raw = span_hz / (target_ticks.max(2) as f64);
    let exp = 10f64.powf(raw.log10().floor());
    for &mult in &[1.0, 2.0, 2.5, 5.0, 10.0] {
        let step = mult * exp;
        if step >= raw {
            return step.max(10.0);
        }
    }
    10.0 * exp
}

fn format_ruler_freq(freq_hz: f64, step_hz: f64) -> String {
    if step_hz >= 1_000_000.0 {
        format!("{:.1}M", freq_hz / 1_000_000.0)
    } else if step_hz >= 100_000.0 {
        format!("{:.2}M", freq_hz / 1_000_000.0)
    } else if step_hz >= 10_000.0 {
        format!("{:.3}M", freq_hz / 1_000_000.0)
    } else if step_hz >= 1_000.0 {
        format!("{:.4}M", freq_hz / 1_000_000.0)
    } else {
        format!("{:.5}M", freq_hz / 1_000_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::freq_manager::{LIST_AMATEUR_RADIO, LIST_FM_BROADCAST};

    #[test]
    fn overlapping_bookmarks_pop_nearest_frequency_and_click_applies_bookmark() {
        let ctx = egui::Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 360.0));
        let mut state = SpectrumInteractionState::default();
        let mut display = DisplaySettings::default();
        let demod = DemodConfig::default();

        let bookmarks = vec![
            FrequencyBookmark {
                name: "STVR Rádio Slovensko (Žilina)".to_string(),
                list_name: LIST_FM_BROADCAST.to_string(),
                frequency_hz: 99_000_000,
                mode: DemodMode::Wfm,
                bandwidth_hz: 190_000.0,
                user_custom: false,
                source: "FMLIST".to_string(),
            },
            FrequencyBookmark {
                name: "Fun Rádio (Žilina - Krížava)".to_string(),
                list_name: LIST_AMATEUR_RADIO.to_string(),
                frequency_hz: 99_200_000,
                mode: DemodMode::Nfm,
                bandwidth_hz: 12_500.0,
                user_custom: false,
                source: "Test".to_string(),
            },
            FrequencyBookmark {
                name: "Europa 2 (Poprad)".to_string(),
                list_name: LIST_FM_BROADCAST.to_string(),
                frequency_hz: 100_900_000,
                mode: DemodMode::Wfm,
                bandwidth_hz: 180_000.0,
                user_custom: false,
                source: "FMLIST".to_string(),
            },
        ];

        // Center = 100.0 MHz, SR = 2.4 MS/s -> visible [98.8, 101.2] MHz across plot_rect [38..1000]
        let plot_left = AXIS_LEFT_GUTTER;
        let plot_w = 1000.0 - plot_left;
        let x_for_hz = |hz: f64| -> f32 {
            plot_left + (((hz - 98_800_000.0) / 2_400_000.0) as f32) * plot_w
        };

        // 1. Hover near 99.18 MHz (overlapping cluster of 99.0M & 99.2M): nearest is 99.2 MHz ("Fun Rádio")
        let hover_992 = Pos2::new(x_for_hz(99_180_000.0), 14.0);
        let raw_hover = egui::RawInput {
            screen_rect: Some(viewport),
            events: vec![egui::Event::PointerMoved(hover_992)],
            ..Default::default()
        };
        let mut out1 = ctx.run_ui(raw_hover, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = show_spectrum(
                    ui,
                    viewport,
                    &mut state,
                    &mut display,
                    100_000_000,
                    100_100_000,
                    2_400_000,
                    &demod,
                    &[],
                    &[],
                    &bookmarks,
                    true,
                    true,
                    BandPlanRegion::ItuR1,
                    None,
                    false,
                );
            });
        });
        out1.textures_delta.clear();
        assert_eq!(
            state.active_popped_bookmark,
            Some((99_200_000, "Fun Rádio (Žilina - Krížava)".to_string()))
        );

        // 2. Move pointer down onto the popped-down pill row (y = 34.0) and click it -> must apply Fun Rádio!
        let click_popped = Pos2::new(x_for_hz(99_150_000.0), 34.0);
        // Frame A: pointer down
        let mut out2 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(viewport),
                events: vec![
                    egui::Event::PointerMoved(click_popped),
                    egui::Event::PointerButton {
                        pos: click_popped,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = show_spectrum(
                        ui,
                        viewport,
                        &mut state,
                        &mut display,
                        100_000_000,
                        100_100_000,
                        2_400_000,
                        &demod,
                        &[],
                        &[],
                        &bookmarks,
                        true,
                        true,
                        BandPlanRegion::ItuR1,
                        None,
                        false,
                    );
                });
            },
        );
        out2.textures_delta.clear();
        // Frame B: pointer release -> click!
        let mut clicked_bm = None;
        let mut raw_tune = None;
        let mut out3 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(viewport),
                events: vec![egui::Event::PointerButton {
                    pos: click_popped,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let act = show_spectrum(
                        ui,
                        viewport,
                        &mut state,
                        &mut display,
                        100_000_000,
                        100_100_000,
                        2_400_000,
                        &demod,
                        &[],
                        &[],
                        &bookmarks,
                        true,
                        true,
                        BandPlanRegion::ItuR1,
                        None,
                        false,
                    );
                    clicked_bm = act.apply_bookmark;
                    raw_tune = act.new_vfo_freq_hz;
                });
            },
        );
        out3.textures_delta.clear();
        let applied = clicked_bm.expect("clicking popped bookmark must return apply_bookmark");
        assert_eq!(applied.frequency_hz, 99_200_000);
        assert_eq!(applied.mode, DemodMode::Nfm);
        assert_eq!(raw_tune, None, "must not double-fire raw click-to-tune");
    }
}
