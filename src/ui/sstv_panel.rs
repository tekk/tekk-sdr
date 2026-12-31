//! SDR++-styled **`SSTV`** sidebar module & detachable high-resolution live image viewer / PNG gallery.

use egui::{
    Align2, Color32, ColorImage, Context, CornerRadius, FontFamily, FontId, Margin, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
};

use crate::dsp::demod::DemodMode;
use crate::dsp::sstv::{SstvDecoderEngine, SstvMode, SstvModeSelection};
use crate::theme;
use crate::ui::icons::{self, IconGlyph};

#[derive(Default)]
pub struct SstvUiState {
    texture: Option<TextureHandle>,
    uploaded_gen: u64,
    uploaded_sel: Option<usize>,
    uploaded_w: usize,
    uploaded_h: usize,
}

impl SstvUiState {
    fn sync_texture(&mut self, ctx: &Context, eng: &SstvDecoderEngine) {
        let (w, h, rgb, _) = eng.displayed_image();
        if w == 0 || h == 0 || rgb.len() != w * h * 3 {
            return;
        }
        let needs_upload = self.texture.is_none()
            || self.uploaded_gen != eng.texture_generation
            || self.uploaded_sel != eng.selected_gallery_index
            || self.uploaded_w != w
            || self.uploaded_h != h;
        if !needs_upload {
            return;
        }

        let img = ColorImage::from_rgb([w, h], rgb);
        if let Some(tex) = &mut self.texture {
            tex.set(img, TextureOptions::LINEAR);
        } else {
            self.texture = Some(ctx.load_texture(
                "tekksdr_sstv_live_preview",
                img,
                TextureOptions::LINEAR,
            ));
        }
        self.uploaded_gen = eng.texture_generation;
        self.uploaded_sel = eng.selected_gallery_index;
        self.uploaded_w = w;
        self.uploaded_h = h;
    }
}

#[derive(Default)]
pub struct SstvUiActions {
    pub toggle_sstv: bool,
    pub tune_preset: Option<(u64, DemodMode, f32)>,
    pub run_self_test: bool,
    pub save_png: bool,
}

impl SstvUiActions {
    pub fn merge(&mut self, other: SstvUiActions) {
        self.toggle_sstv |= other.toggle_sstv;
        if other.tune_preset.is_some() {
            self.tune_preset = other.tune_preset;
        }
        self.run_self_test |= other.run_self_test;
        self.save_png |= other.save_png;
    }
}

pub fn render_sstv_sidebar_section(
    ui: &mut Ui,
    eng: &mut SstvDecoderEngine,
    state: &mut SstvUiState,
) -> SstvUiActions {
    let mut actions = SstvUiActions::default();

    // 1. Header bar: Play/Stop + status + Test + Detach/Dock
    ui.horizontal(|ui| {
        let play_tip = if eng.running {
            "Stop SSTV image decoder"
        } else {
            "Start SSTV image decoder (Auto VIS + Free-Run Sync)"
        };
        if icons::play_stop_button(
            ui,
            eng.running,
            false,
            egui::vec2(28.0, 22.0),
            theme::PLAY_GREEN,
            theme::STOP_RED,
            theme::WARN_AMBER,
        )
        .on_hover_text(play_tip)
        .clicked()
        {
            actions.toggle_sstv = true;
        }

        let (status_txt, status_col) = if !eng.running {
            ("- Idle".to_string(), theme::TEXT_MUTED)
        } else if eng.active_receiving {
            (
                format!(
                    "● {} {}/{}",
                    eng.active_mode.badge(),
                    eng.current_line,
                    eng.live_height
                ),
                theme::PLAY_GREEN,
            )
        } else if !eng.gallery.is_empty() {
            (
                format!(
                    "● {} ({} img)",
                    eng.active_mode.badge(),
                    eng.gallery.len()
                ),
                theme::PLAY_GREEN,
            )
        } else {
            ("● WAIT VIS/SYNC".to_string(), theme::ACCENT_CYAN)
        };
        ui.label(
            RichText::new(status_txt)
                .small()
                .strong()
                .monospace()
                .color(status_col),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let det_tip = if eng.settings.viewer_detached {
                "Dock SSTV viewer back into sidebar"
            } else {
                "Detach high-resolution floating SSTV image viewer"
            };
            if icons::icon_button(
                ui,
                if eng.settings.viewer_detached {
                    IconGlyph::Dock
                } else {
                    IconGlyph::Detach
                },
                egui::vec2(24.0, 22.0),
                true,
            )
            .on_hover_text(det_tip)
            .clicked()
            {
                eng.settings.viewer_detached = !eng.settings.viewer_detached;
            }

            if ui
                .small_button("Test")
                .on_hover_text(
                    "Synthesize and auto-decode a full color SSTV transmission (VIS header + scanlines)",
                )
                .clicked()
            {
                actions.run_self_test = true;
            }
        });
    });

    // 2. Mode selector (`Auto (VIS + Free-Run Sync)` + 16 explicit modes)
    ui.horizontal(|ui| {
        ui.label("Mode");
        egui::ComboBox::from_id_salt("sstv_mode_combo")
            .width((ui.available_width() - 4.0).max(120.0))
            .selected_text(eng.settings.mode_selection.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut eng.settings.mode_selection,
                    SstvModeSelection::Auto,
                    SstvModeSelection::Auto.label(),
                );
                ui.separator();
                ui.label(
                    RichText::new("Martin & Scottie (HF RGB)")
                        .small()
                        .strong()
                        .color(theme::ACCENT_CYAN),
                );
                for m in [
                    SstvMode::MartinM1,
                    SstvMode::MartinM2,
                    SstvMode::ScottieS1,
                    SstvMode::ScottieS2,
                    SstvMode::ScottieDx,
                ] {
                    ui.selectable_value(
                        &mut eng.settings.mode_selection,
                        SstvModeSelection::Manual(m),
                        m.label(),
                    );
                }
                ui.separator();
                ui.label(
                    RichText::new("PD High-Res & ISS / ARISS")
                        .small()
                        .strong()
                        .color(theme::ACCENT_CYAN),
                );
                for m in [
                    SstvMode::Pd50,
                    SstvMode::Pd90,
                    SstvMode::Pd120,
                    SstvMode::Pd160,
                    SstvMode::Pd180,
                    SstvMode::Pd240,
                ] {
                    ui.selectable_value(
                        &mut eng.settings.mode_selection,
                        SstvModeSelection::Manual(m),
                        m.label(),
                    );
                }
                ui.separator();
                ui.label(
                    RichText::new("Robot YCrCb & Monochrome")
                        .small()
                        .strong()
                        .color(theme::ACCENT_CYAN),
                );
                for m in [SstvMode::Robot36, SstvMode::Robot72, SstvMode::Robot24Bw] {
                    ui.selectable_value(
                        &mut eng.settings.mode_selection,
                        SstvModeSelection::Manual(m),
                        m.label(),
                    );
                }
                ui.separator();
                ui.label(
                    RichText::new("Wraase SC2 & Pasokon DX")
                        .small()
                        .strong()
                        .color(theme::ACCENT_CYAN),
                );
                for m in [SstvMode::WraaseSc2_180, SstvMode::PasokonP3] {
                    ui.selectable_value(
                        &mut eng.settings.mode_selection,
                        SstvModeSelection::Manual(m),
                        m.label(),
                    );
                }
            });
    });

    // 3. Verified IARU HF & ARISS ISS SSTV Dial Presets
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(RichText::new("Dial:").small().color(theme::TEXT_MUTED));
        for &(lbl, hz, dmode, bw) in SstvMode::verified_sstv_presets() {
            if ui
                .small_button(lbl)
                .on_hover_text(format!(
                    "Tune {:.3} MHz ({}) & start SSTV auto-decoder",
                    hz as f64 / 1_000_000.0,
                    dmode.label()
                ))
                .clicked()
            {
                actions.tune_preset = Some((hz, dmode, bw));
            }
        }
    });

    // 4. AFC + Auto-Save PNG + Slant correction (`ppm`)
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut eng.settings.afc_enabled, "AFC")
            .on_hover_text("Automatic frequency offset tracking from 1900 Hz VIS leader");
        ui.checkbox(&mut eng.settings.auto_save_png, "Auto-Save PNG")
            .on_hover_text("Automatically download each completed SSTV image as lossless PNG");
    });

    ui.horizontal(|ui| {
        ui.label("Slant");
        let changed = ui
            .add(
                egui::Slider::new(&mut eng.settings.slant_ppm, -400.0..=400.0)
                    .step_by(2.0)
                    .suffix(" ppm"),
            )
            .on_hover_text("Fine horizontal slant / clock-skew correction (re-renders live)")
            .changed();
        if eng.settings.slant_ppm.abs() > 0.5 && ui.small_button("0").clicked() {
            eng.settings.slant_ppm = 0.0;
            eng.sync_slant_if_changed();
        } else if changed {
            eng.sync_slant_if_changed();
        }
    });

    // 5. Save PNG + Gallery Navigation + Clear toolbar
    let can_save = eng.has_savable_image();
    ui.horizontal(|ui| {
        let save_btn = egui::Button::new(
            RichText::new("Save PNG")
                .small()
                .strong()
                .color(if can_save {
                    Color32::WHITE
                } else {
                    theme::TEXT_MUTED
                }),
        )
        .fill(if can_save {
            theme::ACCENT_BLUE
        } else {
            theme::BG_SUBPANEL
        });
        if ui
            .add_enabled(can_save, save_btn)
            .on_hover_text("Download decoded SSTV image as lossless PNG with radio metadata")
            .clicked()
        {
            actions.save_png = true;
        }

        if !eng.gallery.is_empty() {
            let n = eng.gallery.len();
            if eng.active_receiving
                && eng.selected_gallery_index.is_some()
                && ui.small_button("Live").clicked()
            {
                eng.selected_gallery_index = None;
            }
            let cur_idx = eng.selected_gallery_index.unwrap_or(0);
            if ui
                .add_enabled(cur_idx + 1 < n, egui::Button::new("<").small())
                .on_hover_text("Older decoded SSTV frame")
                .clicked()
            {
                eng.selected_gallery_index = Some(cur_idx + 1);
            }
            ui.label(
                RichText::new(format!("{}/{n}", cur_idx + 1))
                    .small()
                    .monospace()
                    .color(theme::ACCENT_CYAN),
            );
            if ui
                .add_enabled(cur_idx > 0, egui::Button::new(">").small())
                .on_hover_text("Newer decoded SSTV frame")
                .clicked()
            {
                eng.selected_gallery_index = Some(cur_idx - 1);
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button("CLR")
                .on_hover_text("Clear SSTV canvas & image gallery")
                .clicked()
            {
                eng.clear_all();
            }
        });
    });

    // 6. Docked 4:3 Live SSTV Image Canvas
    if !eng.settings.viewer_detached {
        let avail_w = ui.available_width().max(160.0);
        let canvas_h = (avail_w * 0.75).clamp(145.0, 245.0);
        render_sstv_canvas(ui, eng, state, egui::vec2(avail_w, canvas_h));
    } else {
        ui.label(
            RichText::new(format!(
                "SSTV viewer detached ({} frames decoded)",
                eng.frames_decoded
            ))
            .small()
            .color(theme::TEXT_MUTED),
        );
    }

    actions
}

fn render_sstv_canvas(
    ui: &mut Ui,
    eng: &SstvDecoderEngine,
    state: &mut SstvUiState,
    desired_size: egui::Vec2,
) {
    state.sync_texture(ui.ctx(), eng);
    let (img_w, img_h, _, meta_caption) = eng.displayed_image();

    egui::Frame::new()
        .fill(Color32::from_rgb(9, 11, 14))
        .stroke(Stroke::new(
            1.0,
            if eng.active_receiving {
                theme::PLAY_GREEN
            } else {
                theme::BORDER_SUBTLE
            },
        ))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(5, 5))
        .show(ui, |ui| {
            let box_w = (desired_size.x - 12.0).max(120.0);
            let box_h = (desired_size.y - 24.0).max(90.0);
            let aspect = (img_w.max(1) as f32) / (img_h.max(1) as f32);
            let (draw_w, draw_h) = if box_w / box_h > aspect {
                (box_h * aspect, box_h)
            } else {
                (box_w, box_w / aspect)
            };

            let (outer_rect, _) =
                ui.allocate_exact_size(egui::vec2(box_w, box_h), Sense::hover());
            let img_rect =
                Rect::from_center_size(outer_rect.center(), egui::vec2(draw_w, draw_h));

            if let Some(tex) = &state.texture {
                let mut mesh = egui::Mesh::with_texture(tex.id());
                mesh.add_rect_with_uv(
                    img_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.painter().add(egui::Shape::mesh(mesh));
            }

            ui.painter().rect_stroke(
                img_rect,
                CornerRadius::same(2),
                Stroke::new(1.0, theme::BORDER_SUBTLE),
                StrokeKind::Inside,
            );

            // Active green scanline cursor while receiving live
            if eng.active_receiving
                && eng.selected_gallery_index.is_none()
                && eng.live_height > 0
                && eng.current_line < eng.live_height
            {
                let y_frac = (eng.current_line as f32) / (eng.live_height as f32);
                let sy = img_rect.top() + y_frac * img_rect.height();
                ui.painter().line_segment(
                    [
                        Pos2::new(img_rect.left(), sy),
                        Pos2::new(img_rect.right(), sy),
                    ],
                    Stroke::new(1.5, theme::PLAY_GREEN),
                );
            } else if !eng.active_receiving
                && eng.current_line == 0
                && eng.gallery.is_empty()
            {
                ui.painter().text(
                    img_rect.center(),
                    Align2::CENTER_CENTER,
                    "SSTV Auto-Detect Ready\n(VIS + Free-Run Sync · Click Test for Demo)",
                    FontId::new(11.0, FontFamily::Monospace),
                    theme::TEXT_MUTED,
                );
            }

            let vis_str = eng
                .last_vis_code
                .map(|v| format!("VIS {v} · "))
                .unwrap_or_default();
            ui.label(
                RichText::new(format!(
                    "{vis_str}{meta_caption} · AFC {:+.1} Hz",
                    eng.afc_offset_hz
                ))
                .small()
                .monospace()
                .color(theme::ACCENT_CYAN),
            );
        });
}

/// Renders the detached high-resolution floating **SSTV — Image Decoder & PNG Gallery** window.
pub fn show_detached_sstv_window(
    ctx: &Context,
    eng: &mut SstvDecoderEngine,
    state: &mut SstvUiState,
) -> SstvUiActions {
    let mut actions = SstvUiActions::default();
    if !eng.settings.viewer_detached {
        return actions;
    }

    let mut open = true;
    egui::Window::new("SSTV — Auto-Detect Image Decoder & PNG Gallery")
        .id(egui::Id::unique("sstv_floating_viewer_window"))
        .open(&mut open)
        .default_size(egui::vec2(590.0, 520.0))
        .min_size(egui::vec2(380.0, 320.0))
        .resizable(true)
        .show(ctx, |ui| {
            let can_save = eng.has_savable_image();
            ui.horizontal(|ui| {
                if icons::play_stop_button(
                    ui,
                    eng.running,
                    false,
                    egui::vec2(26.0, 22.0),
                    theme::PLAY_GREEN,
                    theme::STOP_RED,
                    theme::WARN_AMBER,
                )
                .clicked()
                {
                    actions.toggle_sstv = true;
                }

                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        eng.active_mode.badge(),
                        eng.detection_badge
                    ))
                    .small()
                    .strong()
                    .color(theme::ACCENT_CYAN),
                );

                let save_btn = egui::Button::new(
                    RichText::new("Save PNG").small().strong().color(if can_save {
                        Color32::WHITE
                    } else {
                        theme::TEXT_MUTED
                    }),
                )
                .fill(if can_save {
                    theme::ACCENT_BLUE
                } else {
                    theme::BG_SUBPANEL
                });
                if ui.add_enabled(can_save, save_btn).clicked() {
                    actions.save_png = true;
                }

                if !eng.gallery.is_empty() {
                    let n = eng.gallery.len();
                    let cur = eng.selected_gallery_index.unwrap_or(0);
                    if ui
                        .add_enabled(cur + 1 < n, egui::Button::new("<").small())
                        .clicked()
                    {
                        eng.selected_gallery_index = Some(cur + 1);
                    }
                    ui.label(
                        RichText::new(format!("{}/{n}", cur + 1))
                            .small()
                            .monospace(),
                    );
                    if ui
                        .add_enabled(cur > 0, egui::Button::new(">").small())
                        .clicked()
                    {
                        eng.selected_gallery_index = Some(cur - 1);
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Dock").clicked() {
                        eng.settings.viewer_detached = false;
                    }
                    if ui.small_button("Test").clicked() {
                        actions.run_self_test = true;
                    }
                    if ui.small_button("Clear").clicked() {
                        eng.clear_all();
                    }
                    ui.checkbox(&mut eng.settings.auto_save_png, "Auto-Save");
                });
            });
            ui.separator();
            let avail = ui.available_size();
            render_sstv_canvas(
                ui,
                eng,
                state,
                egui::vec2(avail.x.max(240.0), (avail.y - 4.0).max(180.0)),
            );
        });

    if !open {
        eng.settings.viewer_detached = false;
    }
    actions
}
