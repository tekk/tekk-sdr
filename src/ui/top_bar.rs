use egui::{Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::theme;

pub struct TopBarActions {
    pub toggle_play: bool,
    pub new_vfo_freq_hz: Option<u64>,
}

pub struct TopBarState {
    pub direct_input_open: bool,
    pub direct_input_text: String,
    pub snr_peak_db: f32,
}

impl Default for TopBarState {
    fn default() -> Self {
        Self {
            direct_input_open: false,
            direct_input_text: String::new(),
            snr_peak_db: 0.0,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show_top_bar(
    ui: &mut Ui,
    state: &mut TopBarState,
    sidebar_open: &mut bool,
    is_running: bool,
    is_connecting: bool,
    vfo_freq_hz: u64,
    snr_db: f32,
    source_badge: &str,
    sample_rate_hz: u32,
    bytes_per_sec: f64,
) -> TopBarActions {
    let mut actions = TopBarActions {
        toggle_play: false,
        new_vfo_freq_hz: None,
    };

    state.snr_peak_db = (state.snr_peak_db * 0.985).max(snr_db);

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;

        // 1. SDR++ Sidebar Hamburger Toggle Button
        let menu_btn = egui::Button::new(
            egui::RichText::new("☰")
                .size(18.0)
                .color(if *sidebar_open {
                    theme::ACCENT_CYAN
                } else {
                    theme::TEXT_PRIMARY
                }),
        )
        .min_size(egui::vec2(34.0, 34.0));
        if ui
            .add(menu_btn)
            .on_hover_text("Toggle Left Module Sidebar (Tab)")
            .clicked()
        {
            *sidebar_open = !*sidebar_open;
        }

        // 2. SDR++ Play / Stop Button
        let (play_glyph, play_color, tip) = if is_connecting {
            ("…", theme::WARN_AMBER, "Connecting (click to cancel)")
        } else if is_running {
            ("⏹", theme::STOP_RED, "Stop SDR Stream (Space)")
        } else {
            ("▶", theme::PLAY_GREEN, "Start SDR Stream (Space)")
        };
        let play_btn = egui::Button::new(
            egui::RichText::new(play_glyph)
                .size(18.0)
                .strong()
                .color(play_color),
        )
        .min_size(egui::vec2(36.0, 34.0));
        if ui.add(play_btn).on_hover_text(tip).clicked() {
            actions.toggle_play = true;
        }

        ui.add_space(4.0);

        // 3. Authentic SDR++ 10-Digit Interactive Rolling Frequency Widget (G.MMM.KKK.HHH)
        if let Some(updated_freq) = render_ten_digit_vfo(ui, vfo_freq_hz, state) {
            actions.new_vfo_freq_hz = Some(updated_freq.clamp(10_000, 6_000_000_000));
        }

        // Direct frequency entry popup button (`⌨`)
        let kbd_btn = egui::Button::new(egui::RichText::new("⌨").size(14.0).color(theme::TEXT_MUTED))
            .min_size(egui::vec2(26.0, 32.0));
        let kbd_resp = ui
            .add(kbd_btn)
            .on_hover_text("Direct Frequency Entry (e.g. 100.1M, 145.8, 7074k)");
        if kbd_resp.clicked() {
            state.direct_input_open = !state.direct_input_open;
            if state.direct_input_open {
                state.direct_input_text = format!("{:.6}", vfo_freq_hz as f64 / 1_000_000.0);
            }
        }

        if state.direct_input_open {
            egui::Window::new("Tune Frequency")
                .collapsible(false)
                .resizable(false)
                .fixed_pos(Pos2::new(kbd_resp.rect.left(), kbd_resp.rect.bottom() + 6.0))
                .show(ui.ctx(), |ui| {
                    ui.label("Enter frequency (MHz by default, or suffix k / M / G / Hz):");
                    let edit = ui.text_edit_singleline(&mut state.direct_input_text);
                    edit.request_focus();
                    ui.horizontal(|ui| {
                        let enter_pressed =
                            ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button("Tune").clicked() || enter_pressed {
                            if let Some(hz) = parse_flexible_freq(&state.direct_input_text) {
                                actions.new_vfo_freq_hz = Some(hz);
                            }
                            state.direct_input_open = false;
                        }
                        if ui.button("Cancel").clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            state.direct_input_open = false;
                        }
                    });
                });
        }

        ui.add_space(6.0);

        // 4. SDR++ SNR Meter
        render_snr_meter(ui, snr_db, state.snr_peak_db);

        // 5. Right-side telemetry & branding
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;

            ui.label(
                egui::RichText::new("TekkSDR")
                    .font(FontId::new(14.5, FontFamily::Monospace))
                    .strong()
                    .color(theme::ACCENT_CYAN),
            );

            ui.separator();

            let status_dot = if is_running {
                ("● LIVE", theme::PLAY_GREEN)
            } else if is_connecting {
                ("● INIT", theme::WARN_AMBER)
            } else {
                ("● IDLE", theme::TEXT_MUTED)
            };
            ui.label(
                egui::RichText::new(status_dot.0)
                    .font(FontId::new(11.5, FontFamily::Monospace))
                    .color(status_dot.1),
            );

            let mb_s = bytes_per_sec / (1024.0 * 1024.0);
            let sr_msps = sample_rate_hz as f64 / 1_000_000.0;
            ui.label(
                egui::RichText::new(format!("{source_badge}  |  {sr_msps:.2} MS/s  |  {mb_s:.1} MB/s"))
                    .font(FontId::new(11.5, FontFamily::Monospace))
                    .color(theme::TEXT_MUTED),
            );
        });
    });

    actions
}

fn render_ten_digit_vfo(ui: &mut Ui, freq_hz: u64, _state: &mut TopBarState) -> Option<u64> {
    let mut new_freq: Option<u64> = None;

    // 10 digits: 10^9 down to 10^0 -> G . MMM . KKK . HHH
    const POWERS: [u64; 10] = [
        1_000_000_000,
        100_000_000,
        10_000_000,
        1_000_000,
        100_000,
        10_000,
        1_000,
        100,
        10,
        1,
    ];

    let digit_w = 19.0;
    let dot_w = 8.0;
    let total_w = digit_w * 10.0 + dot_w * 3.0 + 12.0;
    let total_h = 34.0;

    let (outer_rect, _) = ui.allocate_exact_size(egui::vec2(total_w, total_h), Sense::hover());
    ui.painter().rect(
        outer_rect,
        CornerRadius::same(3),
        Color32::from_rgb(13, 15, 18),
        Stroke::new(1.0, theme::BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let mut x = outer_rect.left() + 6.0;
    let mut seen_nonzero = false;

    for (idx, &step) in POWERS.iter().enumerate() {
        let digit = ((freq_hz / step) % 10) as u8;
        if digit > 0 || idx == 9 {
            seen_nonzero = true;
        }

        let d_rect = Rect::from_min_size(
            Pos2::new(x, outer_rect.top() + 2.0),
            egui::vec2(digit_w, total_h - 4.0),
        );
        let id = ui.scope_id().with(("vfo_digit", idx));
        let resp = ui.interact(d_rect, id, Sense::click());

        if resp.hovered() {
            ui.painter().rect_filled(
                d_rect,
                CornerRadius::same(2),
                Color32::from_rgb(36, 52, 70),
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);

            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y > 1.5 {
                new_freq = Some(freq_hz.saturating_add(step));
            } else if scroll_y < -1.5 {
                new_freq = Some(freq_hz.saturating_sub(step));
            }
        }

        if resp.clicked() {
            // Upper half increments, lower half decrements (or plain left click increments if upper/center)
            let click_y = resp
                .interact_pointer_pos()
                .map(|p| p.y)
                .unwrap_or(d_rect.top());
            if click_y <= d_rect.center().y + 4.0 {
                new_freq = Some(freq_hz.saturating_add(step));
            } else {
                new_freq = Some(freq_hz.saturating_sub(step));
            }
        } else if resp.secondary_clicked() {
            new_freq = Some(freq_hz.saturating_sub(step));
        } else if resp.middle_clicked() {
            // Classic SDR++ shortcut: middle-click zeroes all digits below this position
            new_freq = Some((freq_hz / step) * step);
        }

        let color = if resp.hovered() {
            theme::ACCENT_CYAN
        } else if seen_nonzero {
            Color32::from_rgb(242, 246, 252)
        } else {
            theme::TEXT_DIM_DIGIT
        };

        ui.painter().text(
            d_rect.center(),
            Align2::CENTER_CENTER,
            (b'0' + digit) as char,
            FontId::new(23.5, FontFamily::Monospace),
            color,
        );

        x += digit_w;

        // Dots after index 0 (GHz), 3 (MHz), 6 (kHz)
        if idx == 0 || idx == 3 || idx == 6 {
            let dot_rect =
                Rect::from_min_size(Pos2::new(x, outer_rect.top()), egui::vec2(dot_w, total_h));
            ui.painter().text(
                Pos2::new(dot_rect.center().x, outer_rect.bottom() - 8.0),
                Align2::CENTER_CENTER,
                ".",
                FontId::new(22.0, FontFamily::Monospace),
                if seen_nonzero {
                    theme::TEXT_MUTED
                } else {
                    theme::TEXT_DIM_DIGIT
                },
            );
            x += dot_w;
        }
    }

    new_freq
}

fn render_snr_meter(ui: &mut Ui, snr_db: f32, peak_db: f32) {
    let w = 132.0;
    let h = 34.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());

    ui.painter().text(
        Pos2::new(rect.left() + 2.0, rect.top() + 8.0),
        Align2::LEFT_CENTER,
        "SNR",
        FontId::new(10.5, FontFamily::Proportional),
        theme::TEXT_MUTED,
    );
    ui.painter().text(
        Pos2::new(rect.right() - 2.0, rect.top() + 8.0),
        Align2::RIGHT_CENTER,
        format!("{snr_db:4.1} dB"),
        FontId::new(11.0, FontFamily::Monospace),
        theme::TEXT_PRIMARY,
    );

    let bar_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 2.0, rect.top() + 18.0),
        Pos2::new(rect.right() - 2.0, rect.bottom() - 4.0),
    );
    ui.painter().rect(
        bar_rect,
        CornerRadius::same(2),
        Color32::from_rgb(13, 15, 18),
        Stroke::new(1.0, theme::BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let frac = (snr_db / 60.0).clamp(0.0, 1.0);
    if frac > 0.005 {
        let fill_w = (bar_rect.width() - 2.0) * frac;
        let fill_rect = Rect::from_min_size(
            Pos2::new(bar_rect.left() + 1.0, bar_rect.top() + 1.0),
            egui::vec2(fill_w, bar_rect.height() - 2.0),
        );
        let fill_col = if snr_db > 35.0 {
            theme::PLAY_GREEN
        } else if snr_db > 15.0 {
            theme::ACCENT_CYAN
        } else {
            theme::ACCENT_BLUE
        };
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(1), fill_col);
    }

    let peak_frac = (peak_db / 60.0).clamp(0.0, 1.0);
    if peak_frac > 0.02 {
        let px = bar_rect.left() + 1.0 + (bar_rect.width() - 2.0) * peak_frac;
        ui.painter().line_segment(
            [
                Pos2::new(px, bar_rect.top() + 1.0),
                Pos2::new(px, bar_rect.bottom() - 1.0),
            ],
            Stroke::new(1.5, theme::WARN_AMBER),
        );
    }
}

fn parse_flexible_freq(input: &str) -> Option<u64> {
    let s = input.trim().replace('_', "").replace(' ', "");
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let (num_part, mult) = if let Some(v) = lower.strip_suffix("ghz").or_else(|| lower.strip_suffix('g')) {
        (v, 1_000_000_000.0)
    } else if let Some(v) = lower.strip_suffix("mhz").or_else(|| lower.strip_suffix('m')) {
        (v, 1_000_000.0)
    } else if let Some(v) = lower.strip_suffix("khz").or_else(|| lower.strip_suffix('k')) {
        (v, 1_000.0)
    } else if let Some(v) = lower.strip_suffix("hz") {
        (v, 1.0)
    } else {
        // Default: values < 30_000 are interpreted as MHz (e.g. "100.1" -> 100.1 MHz)
        let val: f64 = lower.parse().ok()?;
        let m = if val < 30_000.0 { 1_000_000.0 } else { 1.0 };
        return Some((val * m).round().max(10_000.0) as u64);
    };
    let val: f64 = num_part.parse().ok()?;
    Some((val * mult).round().max(10_000.0) as u64)
}
