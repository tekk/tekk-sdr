use egui::{
    Align2, Color32, ColorImage, CornerRadius, FontFamily, FontId, Mesh, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui,
};

use crate::colormaps::ColorMap;
use crate::theme::{self, AXIS_LEFT_GUTTER};

const WF_WIDTH: usize = 2048;
const WF_HEIGHT: usize = 512;

pub struct WaterfallView {
    texture: Option<TextureHandle>,
    head_row: usize,
    active_colormap: ColorMap,
    lut: [Color32; 256],
    row_pixels: Vec<Color32>,
}

impl Default for WaterfallView {
    fn default() -> Self {
        let cmap = ColorMap::Classic;
        Self {
            texture: None,
            head_row: 0,
            active_colormap: cmap,
            lut: cmap.build_lut(),
            row_pixels: vec![Color32::from_rgb(0, 0, 18); WF_WIDTH],
        }
    }
}

impl WaterfallView {
    fn ensure_texture(&mut self, ctx: &egui::Context) {
        if self.texture.is_none() {
            let blank = ColorImage::new(
                [WF_WIDTH, WF_HEIGHT],
                vec![Color32::from_rgb(0, 0, 16); WF_WIDTH * WF_HEIGHT],
            );
            self.texture = Some(ctx.load_texture(
                "sdrpp_waterfall_ring",
                blank,
                TextureOptions::LINEAR,
            ));
        }
    }

    pub fn set_colormap(&mut self, cmap: ColorMap) {
        if self.active_colormap != cmap {
            self.active_colormap = cmap;
            self.lut = cmap.build_lut();
        }
    }

    /// Uploads a single new FFT row (`2048 x 1` pixels = 8 KB) into the circular GPU texture ring buffer.
    pub fn push_fft_row(
        &mut self,
        ctx: &egui::Context,
        fft_db: &[f32],
        min_db: f32,
        max_db: f32,
        cmap: ColorMap,
    ) {
        if fft_db.is_empty() {
            return;
        }
        self.set_colormap(cmap);
        self.ensure_texture(ctx);

        self.head_row = if self.head_row == 0 {
            WF_HEIGHT - 1
        } else {
            self.head_row - 1
        };

        let range = (max_db - min_db).max(1.0);
        let inv_range = 255.0 / range;
        let n = fft_db.len();

        for x in 0..WF_WIDTH {
            let b0 = (x * n) / WF_WIDTH;
            let b1 = (((x + 1) * n) / WF_WIDTH).max(b0 + 1).min(n);
            let mut peak = -200.0f32;
            for &v in &fft_db[b0..b1] {
                if v > peak {
                    peak = v;
                }
            }
            let idx = ((peak - min_db) * inv_range).clamp(0.0, 255.0) as usize;
            self.row_pixels[x] = self.lut[idx];
        }

        if let Some(tex) = &mut self.texture {
            let row_img = ColorImage::new([WF_WIDTH, 1], self.row_pixels.clone());
            tex.set_partial([0, self.head_row], row_img, TextureOptions::LINEAR);
        }
    }

    /// Renders the Waterfall synchronized 1:1 horizontally with the Spectrum zoom window `[uv_x0, uv_x1]`,
    /// including a left colormap dB scale bar in the 48px axis gutter and click-to-tune interaction.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        uv_x0: f32,
        uv_x1: f32,
        vis_start_hz: f64,
        vis_end_hz: f64,
        vfo_freq_hz: u64,
        min_db: f32,
        max_db: f32,
    ) -> Option<u64> {
        self.ensure_texture(ui.ctx());
        let mut clicked_freq: Option<u64> = None;

        let gutter_rect = Rect::from_min_max(
            rect.min,
            Pos2::new((rect.left() + AXIS_LEFT_GUTTER).min(rect.right()), rect.bottom()),
        );
        let plot_rect = Rect::from_min_max(
            Pos2::new(gutter_rect.right(), rect.top()),
            rect.max,
        );

        // Left gutter: vertical colormap legend bar
        ui.painter().rect_filled(gutter_rect, CornerRadius::ZERO, theme::BG_CANVAS);
        let bar = Rect::from_min_max(
            Pos2::new(gutter_rect.right() - 14.0, gutter_rect.top() + 6.0),
            Pos2::new(gutter_rect.right() - 5.0, gutter_rect.bottom() - 6.0),
        );
        if bar.height() > 16.0 {
            let steps = 32usize;
            let step_h = bar.height() / steps as f32;
            for i in 0..steps {
                let t = 1.0 - (i as f32 / (steps - 1) as f32);
                let lut_idx = (t * 255.0) as usize;
                let seg = Rect::from_min_size(
                    Pos2::new(bar.left(), bar.top() + i as f32 * step_h),
                    egui::vec2(bar.width(), step_h + 0.8),
                );
                ui.painter().rect_filled(seg, CornerRadius::ZERO, self.lut[lut_idx]);
            }
            ui.painter().rect_stroke(
                bar,
                CornerRadius::same(1),
                Stroke::new(1.0, theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            ui.painter().text(
                Pos2::new(bar.left() - 3.0, bar.top() + 4.0),
                Align2::RIGHT_TOP,
                format!("{max_db:.0}"),
                FontId::new(9.5, FontFamily::Monospace),
                theme::TEXT_MUTED,
            );
            ui.painter().text(
                Pos2::new(bar.left() - 3.0, bar.bottom() - 4.0),
                Align2::RIGHT_BOTTOM,
                format!("{min_db:.0}"),
                FontId::new(9.5, FontFamily::Monospace),
                theme::TEXT_MUTED,
            );
        }

        if plot_rect.width() <= 4.0 || plot_rect.height() <= 4.0 {
            return None;
        }

        let resp = ui.interact(plot_rect, ui.scope_id().with("waterfall_canvas"), Sense::click());
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let frac = ((pos.x - plot_rect.left()) / plot_rect.width()).clamp(0.0, 1.0) as f64;
                let hz = vis_start_hz + frac * (vis_end_hz - vis_start_hz);
                if hz > 10_000.0 {
                    clicked_freq = Some(hz.round() as u64);
                }
            }
        }

        if let Some(tex) = &self.texture {
            // Render circular ring buffer using two vertical quads:
            // Top quad: rows [head_row .. WF_HEIGHT]
            // Bottom quad: rows [0 .. head_row]
            let top_rows = WF_HEIGHT - self.head_row;
            let top_frac = top_rows as f32 / WF_HEIGHT as f32;
            let split_y = plot_rect.top() + plot_rect.height() * top_frac;

            let v_head = self.head_row as f32 / WF_HEIGHT as f32;
            let mut mesh = Mesh::with_texture(tex.id());

            if top_rows > 0 {
                let r_top = Rect::from_min_max(plot_rect.min, Pos2::new(plot_rect.right(), split_y));
                let uv_top = Rect::from_min_max(Pos2::new(uv_x0, v_head), Pos2::new(uv_x1, 1.0));
                mesh.add_rect_with_uv(r_top, uv_top, Color32::WHITE);
            }
            if self.head_row > 0 {
                let r_bot = Rect::from_min_max(Pos2::new(plot_rect.left(), split_y), plot_rect.max);
                let uv_bot = Rect::from_min_max(Pos2::new(uv_x0, 0.0), Pos2::new(uv_x1, v_head));
                mesh.add_rect_with_uv(r_bot, uv_bot, Color32::WHITE);
            }
            ui.painter().add(egui::Shape::mesh(mesh));
        }

        // Subtle VFO guide line extending down through the waterfall (classic SDR++ visual cue)
        let span = (vis_end_hz - vis_start_hz).max(1.0);
        let vfo_f = vfo_freq_hz as f64;
        if vfo_f >= vis_start_hz && vfo_f <= vis_end_hz {
            let x = plot_rect.left()
                + ((vfo_f - vis_start_hz) / span) as f32 * plot_rect.width();
            ui.painter().line_segment(
                [Pos2::new(x, plot_rect.top()), Pos2::new(x, plot_rect.bottom())],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 70, 70, 105)),
            );
        }

        ui.painter().rect_stroke(
            plot_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, theme::BORDER_SUBTLE),
            StrokeKind::Inside,
        );

        clicked_freq
    }
}
