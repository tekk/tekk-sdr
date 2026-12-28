use egui::{
    text::LayoutJob, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke,
    TextFormat, TextWrapMode, Ui,
};

use crate::dsp::rtl433::pulse::IsmModFilter;
use crate::dsp::rtl433::terminal::{ColoredSpan, IsmOutputFormat, TermColor, TerminalEntry};
use crate::dsp::rtl433::IsmDecoderEngine;
use crate::theme;

pub const ISM_BAND_PRESETS: &[(&str, u64)] = &[
    ("315M", 315_000_000),
    ("433.92M", 433_920_000),
    ("868.3M", 868_300_000),
    ("915M", 915_000_000),
];

#[derive(Default)]
pub struct IsmUiActions {
    pub toggle_ism_decode: bool,
    pub tune_ism_freq_hz: Option<u64>,
    pub export_ism_jsonl: bool,
    pub run_self_test_iq: bool,
}

impl IsmUiActions {
    pub fn merge(&mut self, other: IsmUiActions) {
        self.toggle_ism_decode |= other.toggle_ism_decode;
        if other.tune_ism_freq_hz.is_some() {
            self.tune_ism_freq_hz = other.tune_ism_freq_hz;
        }
        self.export_ism_jsonl |= other.export_ism_jsonl;
        self.run_self_test_iq |= other.run_self_test_iq;
    }
}

fn resolve_fg_color(fg: TermColor, bold: bool) -> Color32 {
    let c = fg.to_color32();
    if !bold {
        return c;
    }
    let [r, g, b, a] = c.to_array();
    Color32::from_rgba_unmultiplied(
        r.saturating_add(24),
        g.saturating_add(24),
        b.saturating_add(24),
        a,
    )
}

fn append_spans_to_job(job: &mut LayoutJob, spans: &[ColoredSpan], font_size: f32) {
    for span in spans {
        let mut fmt = TextFormat {
            font_id: FontId::new(font_size, FontFamily::Monospace),
            color: resolve_fg_color(span.fg, span.bold),
            ..Default::default()
        };
        if let Some(bg) = span.bg {
            fmt.background = bg.to_color32();
        }
        job.append(&span.text, 0.0, fmt);
    }
}

/// Renders the scrollable colored `rtl_433` terminal buffer (used both docked in the sidebar
/// and inside the detached floating terminal window).
pub fn render_ism_terminal_contents(
    ui: &mut Ui,
    id_salt: &str,
    ism: &mut IsmDecoderEngine,
    min_height: f32,
    max_height: f32,
    term_cols: usize,
) {
    let filter_lc = ism.settings.filter_query.trim().to_ascii_lowercase();
    let out_fmt = ism.settings.output_format;
    let font_size = 11.0;

    egui::Frame::new()
        .fill(Color32::from_rgb(9, 11, 14))
        .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(6, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::both()
                .id_salt(id_salt)
                .auto_shrink([false, false])
                .min_scrolled_height(min_height)
                .max_height(max_height)
                .stick_to_bottom(ism.settings.auto_scroll)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut rendered_any = false;

                    for entry in &ism.entries {
                        match entry {
                            TerminalEntry::Banner(spans) => {
                                if !filter_lc.is_empty() {
                                    let joined: String =
                                        spans.iter().map(|s| s.text.as_str()).collect();
                                    if !joined.to_ascii_lowercase().contains(&filter_lc) {
                                        continue;
                                    }
                                }
                                let mut job = LayoutJob::default();
                                job.wrap.max_width = f32::INFINITY;
                                append_spans_to_job(&mut job, spans, font_size);
                                ui.add(
                                    egui::Label::new(job)
                                        .selectable(true)
                                        .wrap_mode(TextWrapMode::Extend),
                                );
                                rendered_any = true;
                            }
                            TerminalEntry::Event(ev) => {
                                if !ev.matches_filter(&filter_lc) {
                                    continue;
                                }
                                let mut job = LayoutJob::default();
                                job.wrap.max_width = f32::INFINITY;
                                match out_fmt {
                                    IsmOutputFormat::KvColored => {
                                        let lines = ev.format_kv_lines(term_cols);
                                        for (idx, line) in lines.iter().enumerate() {
                                            if idx > 0 {
                                                job.append(
                                                    "\n",
                                                    0.0,
                                                    TextFormat {
                                                        font_id: FontId::new(
                                                            font_size,
                                                            FontFamily::Monospace,
                                                        ),
                                                        ..Default::default()
                                                    },
                                                );
                                            }
                                            append_spans_to_job(&mut job, line, font_size);
                                        }
                                    }
                                    IsmOutputFormat::JsonColored => {
                                        let spans = ev.format_json_line();
                                        append_spans_to_job(&mut job, &spans, font_size);
                                    }
                                }
                                ui.add(
                                    egui::Label::new(job)
                                        .selectable(true)
                                        .wrap_mode(TextWrapMode::Extend),
                                );
                                rendered_any = true;
                            }
                        }
                    }

                    if !rendered_any {
                        ui.label(
                            RichText::new("No matching rtl_433 entries.")
                                .font(FontId::new(font_size, FontFamily::Monospace))
                                .color(theme::TEXT_MUTED),
                        );
                    }
                });
        });
}

/// Renders the `"ISM decode"` sidebar module body.
pub fn show_ism_sidebar_section(
    ui: &mut Ui,
    ism: &mut IsmDecoderEngine,
    sdr_running: bool,
    vfo_freq_hz: u64,
) -> IsmUiActions {
    let mut actions = IsmUiActions::default();

    // Row 1: Play / Stop button + status badge + packet count + Detach / Dock toggle
    ui.horizontal(|ui| {
        if !ism.running {
            let btn = egui::Button::new(
                RichText::new("▶ Play")
                    .strong()
                    .color(theme::PLAY_GREEN),
            );
            if ui
                .add(btn)
                .on_hover_text("Start pure-Rust rtl_433 OOK/FSK ISM decoder")
                .clicked()
            {
                actions.toggle_ism_decode = true;
            }
        } else {
            let btn = egui::Button::new(
                RichText::new("⏹ Stop")
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(theme::STOP_RED);
            if ui
                .add(btn)
                .on_hover_text("Stop rtl_433 ISM decoder")
                .clicked()
            {
                actions.toggle_ism_decode = true;
            }
        }

        let (badge_txt, badge_col) = if ism.running && sdr_running {
            ("● LIVE", theme::PLAY_GREEN)
        } else if ism.running {
            ("● ARMED", theme::WARN_AMBER)
        } else {
            ("- Idle", theme::TEXT_MUTED)
        };
        ui.label(
            RichText::new(badge_txt)
                .font(FontId::new(11.0, FontFamily::Monospace))
                .strong()
                .color(badge_col),
        );
        ui.label(
            RichText::new(format!("{} pkts", ism.packets_decoded))
                .font(FontId::new(11.0, FontFamily::Monospace))
                .color(theme::ACCENT_CYAN),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (det_lbl, det_tip) = if ism.settings.terminal_detached {
                ("↙ Dock", "Dock terminal back into the ISM decode section")
            } else {
                ("⧉ Detach", "Pop out colored rtl_433 terminal into a floating window")
            };
            let det_btn = egui::Button::new(
                RichText::new(det_lbl).small().strong().color(
                    if ism.settings.terminal_detached {
                        theme::WARN_AMBER
                    } else {
                        theme::ACCENT_CYAN
                    },
                ),
            );
            if ui.add(det_btn).on_hover_text(det_tip).clicked() {
                ism.settings.terminal_detached = !ism.settings.terminal_detached;
            }
        });
    });

    if ism.running && !sdr_running {
        ui.label(
            RichText::new("Start main SDR stream (top ▶) for live RF, or click Test IQ.")
                .small()
                .color(theme::WARN_AMBER),
        );
    }

    // Row 2: Quick Sub-GHz ISM band tuning buttons
    ui.horizontal(|ui| {
        ui.label(RichText::new("Band:").small().color(theme::TEXT_MUTED));
        for &(lbl, hz) in ISM_BAND_PRESETS {
            let active = vfo_freq_hz.abs_diff(hz) <= 150_000;
            if ui
                .selectable_label(active, RichText::new(lbl).small().monospace())
                .on_hover_text(format!("Tune VFO to {:.3} MHz ISM band", hz as f64 / 1e6))
                .clicked()
            {
                actions.tune_ism_freq_hz = Some(hz);
            }
        }
    });

    // Row 3: Modulation filter & output format (`KV (rtl_433)` vs `JSON (-F json)`)
    ui.horizontal(|ui| {
        ui.label("Mod");
        egui::ComboBox::from_id_salt("ism_mod_filter_combo")
            .width(108.0)
            .selected_text(ism.settings.mod_filter.label())
            .show_ui(ui, |ui| {
                for m in IsmModFilter::ALL {
                    ui.selectable_value(&mut ism.settings.mod_filter, m, m.label());
                }
            });

        ui.label("Out");
        egui::ComboBox::from_id_salt("ism_out_fmt_combo")
            .width(92.0)
            .selected_text(ism.settings.output_format.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut ism.settings.output_format,
                    IsmOutputFormat::KvColored,
                    IsmOutputFormat::KvColored.label(),
                );
                ui.selectable_value(
                    &mut ism.settings.output_format,
                    IsmOutputFormat::JsonColored,
                    IsmOutputFormat::JsonColored.label(),
                );
            });
    });

    // Row 4: Min SNR threshold + `-A` Pulse Analyzer toggle
    ui.horizontal(|ui| {
        ui.label("SNR");
        ui.add(
            egui::Slider::new(&mut ism.settings.snr_threshold_db, 5.0..=24.0)
                .suffix(" dB")
                .fixed_decimals(1),
        );
        ui.checkbox(&mut ism.settings.pulse_analyzer, "-A")
            .on_hover_text("rtl_433 -A pulse analyzer: log unknown OOK/FSK pulse bursts");
    });

    // Row 5: Filter input + Auto-scroll toggle
    ui.horizontal(|ui| {
        let filter_w = (ui.available_width() - 66.0).max(72.0);
        ui.add(
            egui::TextEdit::singleline(&mut ism.settings.filter_query)
                .hint_text("Filter model / id...")
                .desired_width(filter_w),
        );
        ui.checkbox(&mut ism.settings.auto_scroll, "Follow")
            .on_hover_text("Auto-scroll terminal to newest decoded packet");
    });

    // Row 6: Action buttons (Test IQ, Export JSONL, Clear)
    ui.horizontal(|ui| {
        if ui
            .small_button("Test IQ")
            .on_hover_text("Feed synthesized 433.92M OOK & 868.3M FSK IQ burst through DSP decoder")
            .clicked()
        {
            actions.run_self_test_iq = true;
        }
        if ui
            .small_button("Save .jsonl")
            .on_hover_text("Download decoded packets as NDJSON (.jsonl)")
            .clicked()
        {
            actions.export_ism_jsonl = true;
        }
        if ui
            .small_button("Clear")
            .on_hover_text("Clear rtl_433 terminal output")
            .clicked()
        {
            ism.clear_terminal();
        }
    });

    ui.add_space(2.0);

    // Docked terminal or detached indicator card
    if !ism.settings.terminal_detached {
        let cols = ((ui.available_width() - 14.0) / 6.6).floor() as usize;
        render_ism_terminal_contents(
            ui,
            "ism_sidebar_terminal_scroll",
            ism,
            220.0,
            255.0,
            cols.clamp(48, 108),
        );
    } else {
        egui::Frame::new()
            .fill(Color32::from_rgb(13, 17, 22))
            .stroke(Stroke::new(1.0, theme::ACCENT_BLUE))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(8, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("⧉ Detached in window")
                            .small()
                            .color(theme::ACCENT_CYAN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("↙ Dock").clicked() {
                            ism.settings.terminal_detached = false;
                        }
                    });
                });
            });
    }

    actions
}

/// Renders the detached, draggable, resizable floating `rtl_433` colored terminal window.
pub fn show_detached_ism_terminal_window(
    ctx: &egui::Context,
    ism: &mut IsmDecoderEngine,
    sdr_running: bool,
    vfo_freq_hz: u64,
) -> IsmUiActions {
    let mut actions = IsmUiActions::default();
    if !ism.settings.terminal_detached {
        return actions;
    }

    let mut open_flag = ism.settings.terminal_detached;
    let mut dock_clicked = false;

    let win_frame = egui::Frame::new()
        .fill(theme::BG_PANEL)
        .stroke(Stroke::new(1.2, theme::ACCENT_BLUE))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 7));

    egui::Window::new("rtl_433 - ISM Decode Terminal")
        .id(egui::Id::unique("rtl433_detached_terminal_window"))
        .open(&mut open_flag)
        .default_pos(egui::pos2(362.0, 68.0))
        .default_size(egui::vec2(690.0, 410.0))
        .min_size(egui::vec2(360.0, 210.0))
        .resizable(true)
        .collapsible(true)
        .frame(win_frame)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if !ism.running {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("▶ Play").strong().color(theme::PLAY_GREEN),
                            ),
                        )
                        .clicked()
                    {
                        actions.toggle_ism_decode = true;
                    }
                } else if ui
                    .add(
                        egui::Button::new(
                            RichText::new("⏹ Stop").strong().color(Color32::WHITE),
                        )
                        .fill(theme::STOP_RED),
                    )
                    .clicked()
                {
                    actions.toggle_ism_decode = true;
                }

                let (status_txt, status_col) = if ism.running && sdr_running {
                    ("● 250k IF LIVE", theme::PLAY_GREEN)
                } else if ism.running {
                    ("● ARMED", theme::WARN_AMBER)
                } else {
                    ("- Idle", theme::TEXT_MUTED)
                };
                ui.label(
                    RichText::new(format!(
                        "{status_txt}  |  {:.3} MHz  |  {} pkts ({} bursts)",
                        vfo_freq_hz as f64 / 1e6,
                        ism.packets_decoded,
                        ism.pulses_inspected
                    ))
                    .font(FontId::new(11.0, FontFamily::Monospace))
                    .color(status_col),
                );

                ui.separator();
                for &(lbl, hz) in ISM_BAND_PRESETS {
                    let active = vfo_freq_hz.abs_diff(hz) <= 150_000;
                    if ui
                        .selectable_label(active, RichText::new(lbl).small().monospace())
                        .clicked()
                    {
                        actions.tune_ism_freq_hz = Some(hz);
                    }
                }

                ui.separator();
                egui::ComboBox::from_id_salt("ism_detached_fmt_combo")
                    .width(102.0)
                    .selected_text(ism.settings.output_format.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut ism.settings.output_format,
                            IsmOutputFormat::KvColored,
                            IsmOutputFormat::KvColored.label(),
                        );
                        ui.selectable_value(
                            &mut ism.settings.output_format,
                            IsmOutputFormat::JsonColored,
                            IsmOutputFormat::JsonColored.label(),
                        );
                    });

                ui.add(
                    egui::TextEdit::singleline(&mut ism.settings.filter_query)
                        .hint_text("Filter...")
                        .desired_width(110.0),
                );
                ui.checkbox(&mut ism.settings.auto_scroll, "Follow");

                if ui
                    .small_button("Test IQ")
                    .on_hover_text("Run synthesized OOK/FSK IQ burst through DSP decoder")
                    .clicked()
                {
                    actions.run_self_test_iq = true;
                }
                if ui.small_button("JSONL").clicked() {
                    actions.export_ism_jsonl = true;
                }
                if ui.small_button("Clear").clicked() {
                    ism.clear_terminal();
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("↙ Dock").small().strong().color(theme::ACCENT_CYAN),
                        ),
                    )
                    .on_hover_text("Dock terminal back into left sidebar")
                    .clicked()
                {
                    dock_clicked = true;
                }
            });

            ui.add_space(4.0);
            let avail_h = ui.available_height().max(130.0);
            let cols = ((ui.available_width() - 16.0) / 6.6).floor() as usize;
            render_ism_terminal_contents(
                ui,
                "ism_detached_window_scroll",
                ism,
                avail_h,
                avail_h,
                cols.clamp(54, 136),
            );
        });

    if !open_flag || dock_clicked {
        ism.settings.terminal_detached = false;
    }

    actions
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect};

    #[test]
    fn ism_decode_docked_and_detached_terminal_renders_cleanly() {
        let ctx = egui::Context::default();
        let mut app = crate::TekkSdrApp::new_with_storage(&ctx, None);

        crate::app::enqueue_external_cmd(crate::app::ExternalControlCmd::TuneVfo(433_920_000));
        crate::app::enqueue_external_cmd(crate::app::ExternalControlCmd::StartIsmDecode);
        crate::app::enqueue_external_cmd(crate::app::ExternalControlCmd::InjectIsmSelfTest);
        crate::app::enqueue_external_cmd(crate::app::ExternalControlCmd::InjectIsmSelfTest);

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1366.0, 820.0))),
            ..Default::default()
        };

        // Pass 1: Docked inside left sidebar
        let mut out_docked = ctx.run_ui(raw.clone(), |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out_docked.textures_delta.clear();
        assert!(!out_docked.shapes.is_empty());

        let telem = crate::app::read_latest_telemetry_json();
        assert!(telem.contains("\"ism_running\":true"), "got {telem}");
        assert!(telem.contains("\"ism_packets_decoded\":2"), "got {telem}");

        // Pass 2: Detached floating terminal window
        crate::app::enqueue_external_cmd(crate::app::ExternalControlCmd::SetIsmDetached(true));
        let mut out_detached = ctx.run_ui(raw, |ui| {
            app.step_logic(ui.ctx());
            app.show_ui(ui);
        });
        out_detached.textures_delta.clear();
        assert!(!out_detached.shapes.is_empty());
        let telem2 = crate::app::read_latest_telemetry_json();
        assert!(telem2.contains("\"ism_detached\":true"), "got {telem2}");
    }
}
