use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
};

use crate::theme;
use crate::ui::icons::{self, IconGlyph};

pub struct TopBarActions {
    pub toggle_play: bool,
    pub new_vfo_freq_hz: Option<u64>,
    pub show_software_renderer_info: bool,
    pub request_landscape_fullscreen: bool,
}

pub struct TopBarState {
    pub direct_input_open: bool,
    pub direct_input_text: String,
    pub snr_peak_db: f32,
    pub vfo_wheel_digit: Option<usize>,
    pub vfo_wheel_accum: f32,
    pub vfo_last_wheel_event_time: f64,
    pub vfo_last_wheel_step_time: f64,
    pub vfo_last_wheel_dir: i32,
}

impl Default for TopBarState {
    fn default() -> Self {
        Self {
            direct_input_open: false,
            direct_input_text: String::new(),
            snr_peak_db: 0.0,
            vfo_wheel_digit: None,
            vfo_wheel_accum: 0.0,
            vfo_last_wheel_event_time: f64::NEG_INFINITY,
            vfo_last_wheel_step_time: f64::NEG_INFINITY,
            vfo_last_wheel_dir: 0,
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
    snap_step_hz: u64,
    snr_db: f32,
    source_badge: &str,
    sample_rate_hz: u32,
    bytes_per_sec: f64,
    is_software_renderer: bool,
    is_mobile: bool,
    is_portrait: bool,
    rds_ps: Option<&str>,
) -> TopBarActions {
    let mut actions = TopBarActions {
        toggle_play: false,
        new_vfo_freq_hz: None,
        show_software_renderer_info: false,
        request_landscape_fullscreen: false,
    };

    state.snr_peak_db = (state.snr_peak_db * 0.985).max(snr_db);
    let step = snap_step_hz.max(10_000);

    if is_portrait {
        // Two-row compact portrait toolbar + Landscape orientation banner
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
            ui.horizontal(|ui| {
                let btn_h = 30.0;
                let menu_btn = egui::Button::new(
                    egui::RichText::new("☰")
                        .size(16.0)
                        .color(if *sidebar_open {
                            theme::ACCENT_CYAN
                        } else {
                            theme::TEXT_PRIMARY
                        }),
                )
                .min_size(egui::vec2(30.0, btn_h));
                if ui.add(menu_btn).clicked() {
                    *sidebar_open = !*sidebar_open;
                }

                if icons::play_stop_button(
                    ui,
                    is_running,
                    is_connecting,
                    egui::vec2(32.0, btn_h),
                    theme::PLAY_GREEN,
                    theme::STOP_RED,
                    theme::WARN_AMBER,
                )
                .clicked()
                {
                    actions.toggle_play = true;
                }

                if ui
                    .add(egui::Button::new("−").min_size(egui::vec2(24.0, btn_h)))
                    .clicked()
                {
                    actions.new_vfo_freq_hz = Some(vfo_freq_hz.saturating_sub(step));
                }

                if let Some(updated) = render_ten_digit_vfo(ui, state, vfo_freq_hz, true, btn_h) {
                    actions.new_vfo_freq_hz = Some(updated.clamp(10_000, 6_000_000_000));
                }

                if ui
                    .add(egui::Button::new("+").min_size(egui::vec2(24.0, btn_h)))
                    .clicked()
                {
                    actions.new_vfo_freq_hz = Some(vfo_freq_hz.saturating_add(step));
                }

                let kbd_resp =
                    icons::icon_button(ui, IconGlyph::Keyboard, egui::vec2(28.0, btn_h), true);
                handle_direct_freq_popup(ui, state, vfo_freq_hz, &kbd_resp, &mut actions);
            });

            // Row 2: Landscape prompt + Fullscreen/Landscape lock button + live status
            ui.horizontal(|ui| {
                if icons::icon_text_button(
                    ui,
                    IconGlyph::Fullscreen,
                    "Otočiť na šírku (Landscape)",
                    true,
                    true,
                )
                .clicked()
                {
                    actions.request_landscape_fullscreen = true;
                }

                if let Some(ps) = rds_ps.filter(|s| !s.trim().is_empty()) {
                    let pill = format_live_top_pill(ps, true);
                    ui.label(
                        egui::RichText::new(pill)
                            .font(FontId::new(10.5, FontFamily::Monospace))
                            .strong()
                            .color(theme::PLAY_GREEN),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let status_dot = if is_running {
                        ("● LIVE", theme::PLAY_GREEN)
                    } else if is_connecting {
                        ("● INIT", theme::WARN_AMBER)
                    } else {
                        ("● IDLE", theme::TEXT_MUTED)
                    };
                    ui.label(
                        egui::RichText::new(status_dot.0)
                            .font(FontId::new(10.5, FontFamily::Monospace))
                            .color(status_dot.1),
                    );
                    if is_software_renderer {
                        let sw_btn = egui::Button::new(
                            egui::RichText::new("⚠ SW")
                                .font(FontId::new(10.0, FontFamily::Monospace))
                                .color(theme::WARN_AMBER),
                        )
                        .fill(Color32::from_rgb(46, 34, 14));
                        if ui.add(sw_btn).clicked() {
                            actions.show_software_renderer_info = true;
                        }
                    }
                });
            });
        });
        return actions;
    }

    // Single-row Desktop & Mobile Landscape toolbar
    let btn_h = if is_mobile { 29.0 } else { 34.0 };
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = if is_mobile { 5.0 } else { 8.0 };

        // 1. SDR++ Sidebar Hamburger Toggle Button
        let menu_btn = egui::Button::new(
            egui::RichText::new("☰")
                .size(if is_mobile { 16.0 } else { 18.0 })
                .color(if *sidebar_open {
                    theme::ACCENT_CYAN
                } else {
                    theme::TEXT_PRIMARY
                }),
        )
        .min_size(egui::vec2(if is_mobile { 30.0 } else { 34.0 }, btn_h));
        if ui
            .add(menu_btn)
            .on_hover_text("Toggle Left Module Sidebar (Tab)")
            .clicked()
        {
            *sidebar_open = !*sidebar_open;
        }

        // 2. SDR++ Play / Stop Button (pure flat green vector triangle / red vector square)
        let tip = if is_connecting {
            "Connecting (click to cancel)"
        } else if is_running {
            "Stop SDR Stream (Space)"
        } else {
            "Start SDR Stream (Space)"
        };
        if icons::play_stop_button(
            ui,
            is_running,
            is_connecting,
            egui::vec2(if is_mobile { 32.0 } else { 36.0 }, btn_h),
            theme::PLAY_GREEN,
            theme::STOP_RED,
            theme::WARN_AMBER,
        )
        .on_hover_text(tip)
        .clicked()
        {
            actions.toggle_play = true;
        }

        if is_mobile {
            if ui
                .add(egui::Button::new("−").min_size(egui::vec2(24.0, btn_h)))
                .on_hover_text("Step VFO down")
                .clicked()
            {
                actions.new_vfo_freq_hz = Some(vfo_freq_hz.saturating_sub(step));
            }
        } else {
            ui.add_space(2.0);
        }

        // 3. Authentic SDR++ 10-Digit Interactive Rolling Frequency Widget
        if let Some(updated_freq) = render_ten_digit_vfo(ui, state, vfo_freq_hz, is_mobile, btn_h) {
            actions.new_vfo_freq_hz = Some(updated_freq.clamp(10_000, 6_000_000_000));
        }

        if is_mobile
            && ui
                .add(egui::Button::new("+").min_size(egui::vec2(24.0, btn_h)))
                .on_hover_text("Step VFO up")
                .clicked()
        {
            actions.new_vfo_freq_hz = Some(vfo_freq_hz.saturating_add(step));
        }

        // Direct frequency entry popup button (monochrome vector keyboard icon)
        let kbd_resp = icons::icon_button(ui, IconGlyph::Keyboard, egui::vec2(28.0, btn_h), true)
            .on_hover_text("Direct Frequency Entry (e.g. 100.1M, 145.8, 7074k)");
        handle_direct_freq_popup(ui, state, vfo_freq_hz, &kbd_resp, &mut actions);

        if ui.available_width() > 260.0 {
            render_snr_meter(
                ui,
                snr_db,
                state.snr_peak_db,
                if is_mobile { 86.0 } else { 132.0 },
                btn_h,
            );
        }

        if let Some(ps) = rds_ps.filter(|s| !s.trim().is_empty()) {
            let avail = ui.available_width();
            if avail > 210.0 {
                let raw_pill = format_live_top_pill(ps, false);
                // Reserve ~175 px on the right for `● IDLE | TekkSDR` so the pill never collides
                let max_chars = (((avail - 185.0).max(64.0)) / 7.0) as usize;
                let pill = if raw_pill.chars().count() > max_chars && max_chars > 6 {
                    let mut s: String = raw_pill.chars().take(max_chars - 1).collect();
                    s.push('…');
                    s
                } else {
                    raw_pill
                };
                egui::Frame::new()
                    .fill(Color32::from_rgb(16, 32, 28))
                    .stroke(Stroke::new(1.0, theme::PLAY_GREEN))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(pill)
                                .font(FontId::new(11.0, FontFamily::Monospace))
                                .strong()
                                .color(theme::PLAY_GREEN),
                        );
                    });
            }
        }

        // 5. Right-side telemetry & branding
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = if is_mobile { 6.0 } else { 10.0 };

            if is_mobile {
                if icons::icon_button(ui, IconGlyph::Fullscreen, egui::vec2(26.0, btn_h), true)
                    .on_hover_text("Fullscreen Landscape")
                    .clicked()
                {
                    actions.request_landscape_fullscreen = true;
                }
            } else {
                ui.label(
                    egui::RichText::new("TekkSDR")
                        .font(FontId::new(14.5, FontFamily::Monospace))
                        .strong()
                        .color(theme::ACCENT_CYAN),
                );
                ui.separator();
            }

            let status_dot = if is_running {
                ("● LIVE", theme::PLAY_GREEN)
            } else if is_connecting {
                ("● INIT", theme::WARN_AMBER)
            } else {
                ("● IDLE", theme::TEXT_MUTED)
            };
            ui.label(
                egui::RichText::new(status_dot.0)
                    .font(FontId::new(if is_mobile { 10.5 } else { 11.5 }, FontFamily::Monospace))
                    .color(status_dot.1),
            );

            if !is_mobile && ui.available_width() > 285.0 {
                let mb_s = bytes_per_sec / (1024.0 * 1024.0);
                let sr_msps = sample_rate_hz as f64 / 1_000_000.0;
                ui.label(
                    egui::RichText::new(format!(
                        "{source_badge}  |  {sr_msps:.2} MS/s  |  {mb_s:.1} MB/s"
                    ))
                    .font(FontId::new(11.5, FontFamily::Monospace))
                    .color(theme::TEXT_MUTED),
                );
            } else if !is_mobile && ui.available_width() > 130.0 {
                let sr_msps = sample_rate_hz as f64 / 1_000_000.0;
                ui.label(
                    egui::RichText::new(format!("{sr_msps:.2} MS/s"))
                        .font(FontId::new(11.5, FontFamily::Monospace))
                        .color(theme::TEXT_MUTED),
                );
            }

            if is_software_renderer {
                let lbl = if is_mobile { "⚠ SW" } else { "⚠ SW RENDER" };
                let sw_btn = egui::Button::new(
                    egui::RichText::new(lbl)
                        .font(FontId::new(10.5, FontFamily::Monospace))
                        .strong()
                        .color(theme::WARN_AMBER),
                )
                .fill(Color32::from_rgb(46, 34, 14))
                .stroke(Stroke::new(1.0, theme::WARN_AMBER));
                if ui
                    .add(sw_btn)
                    .on_hover_text(
                        "Running in fallback Canvas 2D software-rendering mode (click for details)",
                    )
                    .clicked()
                {
                    actions.show_software_renderer_info = true;
                }
            }
        });
    });

    actions
}

fn format_live_top_pill(raw: &str, colon_for_rds: bool) -> String {
    let t = raw.trim();
    const PREFIXED_BADGES: &[&str] = &[
        "RDS ", "DV ", "HF ", "SSTV ", "FT8 ", "FT4 ", "WSPR ", "JT65 ", "JT9 ", "JT4 ", "Q65 ",
        "MSK144 ", "FST4 ", "FST4W ", "SFOX ", "ECHO ", "FCAL ", "PSK31 ", "PSK63 ", "PSK125 ",
        "PSK250 ", "QPSK31 ", "QPSK63 ", "QPSK125 ", "RADEv1 ", "RADEv2 ", "VARA",
    ];
    if PREFIXED_BADGES.iter().any(|p| t.starts_with(p)) {
        t.to_string()
    } else if colon_for_rds {
        format!("RDS: {t}")
    } else {
        format!("RDS {t}")
    }
}

fn handle_direct_freq_popup(
    ui: &mut Ui,
    state: &mut TopBarState,
    vfo_freq_hz: u64,
    kbd_resp: &egui::Response,
    actions: &mut TopBarActions,
) {
    if kbd_resp.clicked() {
        state.direct_input_open = !state.direct_input_open;
        if state.direct_input_open {
            state.direct_input_text = format!("{:.6}", vfo_freq_hz as f64 / 1_000_000.0);
        }
    }

    if state.direct_input_open {
        let screen = ui.ctx().content_rect();
        let popup_w = (screen.width() - 24.0).clamp(220.0, 320.0);
        let max_x = (screen.right() - popup_w - 8.0).max(screen.left() + 8.0);
        let popup_x = kbd_resp.rect.left().clamp(screen.left() + 8.0, max_x);

        egui::Window::new("Tune Frequency")
            .collapsible(false)
            .resizable(false)
            .fixed_pos(Pos2::new(popup_x, kbd_resp.rect.bottom() + 6.0))
            .fixed_size(egui::vec2(popup_w, 0.0))
            .show(ui.ctx(), |ui| {
                ui.label("Frequency (MHz by default, or suffix k / M / G / Hz):");
                let edit = ui.text_edit_singleline(&mut state.direct_input_text);
                edit.request_focus();
                ui.horizontal(|ui| {
                    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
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
}

/// Consumes raw `Event::MouseWheel` events for a single hovered VFO digit so one physical
/// mouse wheel notch ALWAYS changes the digit by at most `±1` (never multiplied across
/// `egui`'s multi-frame `smooth_scroll_delta` decay or OS multi-line scroll multipliers).
fn consume_vfo_digit_wheel_step(ui: &mut Ui, state: &mut TopBarState, digit_idx: usize) -> i32 {
    const DISCRETE_WHEEL_MIN_POINTS: f32 = 12.0;
    const TRACKPAD_STEP_POINTS: f32 = 24.0;
    const HIGH_RES_BURST_COALESCE_SEC: f64 = 0.042;

    let (now, total_y, has_wheel_ev, is_discrete_notch) = ui.input(|i| {
        let mut sum_y = 0.0f32;
        let mut found = false;
        let mut discrete = false;
        for ev in &i.events {
            if let egui::Event::MouseWheel { unit, delta, .. } = ev {
                if delta.y.abs() > f32::EPSILON {
                    found = true;
                    sum_y += delta.y;
                    match unit {
                        egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => {
                            discrete = true;
                        }
                        egui::MouseWheelUnit::Point => {
                            if delta.y.abs() >= DISCRETE_WHEEL_MIN_POINTS {
                                discrete = true;
                            }
                        }
                    }
                }
            }
        }
        (i.time, sum_y, found, discrete)
    });

    // Suppress egui's multi-frame exponential smooth_scroll_delta while hovering a VFO digit
    ui.input_mut(|i| {
        i.smooth_scroll_delta = egui::Vec2::ZERO;
    });

    if !has_wheel_ev || total_y.abs() <= f32::EPSILON {
        if now - state.vfo_last_wheel_event_time > 0.25 {
            state.vfo_wheel_accum = 0.0;
        }
        return 0;
    }

    if state.vfo_wheel_digit != Some(digit_idx) || (now - state.vfo_last_wheel_event_time) > 0.30 {
        state.vfo_wheel_digit = Some(digit_idx);
        state.vfo_wheel_accum = 0.0;
    }
    state.vfo_last_wheel_event_time = now;

    if is_discrete_notch {
        let dir = if total_y > 0.0 { 1 } else { -1 };
        let dt_since_step = now - state.vfo_last_wheel_step_time;
        // Coalesce sub-detent bursts emitted within <42 ms by high-resolution mouse wheels
        if dir == state.vfo_last_wheel_dir && (0.0..HIGH_RES_BURST_COALESCE_SEC).contains(&dt_since_step)
        {
            state.vfo_wheel_accum = 0.0;
            return 0;
        }
        state.vfo_wheel_accum = 0.0;
        state.vfo_last_wheel_step_time = now;
        state.vfo_last_wheel_dir = dir;
        return dir;
    }

    // Fine trackpad pixel scrolling: accumulate gently and step by ±1 per threshold
    if state.vfo_wheel_accum != 0.0 && state.vfo_wheel_accum.signum() != total_y.signum() {
        state.vfo_wheel_accum = total_y;
    } else {
        state.vfo_wheel_accum += total_y;
    }

    if state.vfo_wheel_accum.abs() >= TRACKPAD_STEP_POINTS {
        let dir = if state.vfo_wheel_accum > 0.0 { 1 } else { -1 };
        state.vfo_wheel_accum = 0.0;
        state.vfo_last_wheel_step_time = now;
        state.vfo_last_wheel_dir = dir;
        dir
    } else {
        0
    }
}

fn render_ten_digit_vfo(
    ui: &mut Ui,
    state: &mut TopBarState,
    freq_hz: u64,
    compact: bool,
    total_h: f32,
) -> Option<u64> {
    let mut new_freq: Option<u64> = None;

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

    let avail = ui.available_width();
    let (digit_w, dot_w, font_sz) = if compact && avail < 235.0 {
        (12.5, 5.0, 15.5)
    } else if compact {
        (14.5, 6.0, 17.5)
    } else {
        (19.0, 8.0, 23.5)
    };
    let pad_x = if compact { 4.0 } else { 6.0 };
    let total_w = digit_w * 10.0 + dot_w * 3.0 + pad_x * 2.0;

    let (outer_rect, _) = ui.allocate_exact_size(egui::vec2(total_w, total_h), Sense::hover());
    ui.painter().rect(
        outer_rect,
        CornerRadius::same(3),
        Color32::from_rgb(13, 15, 18),
        Stroke::new(1.0, theme::BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let mut x = outer_rect.left() + pad_x;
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

            let wheel_step = consume_vfo_digit_wheel_step(ui, state, idx);
            if wheel_step > 0 {
                new_freq = Some(freq_hz.saturating_add(step));
            } else if wheel_step < 0 {
                new_freq = Some(freq_hz.saturating_sub(step));
            }
        }

        if resp.clicked() {
            let click_y = resp
                .interact_pointer_pos()
                .map(|p| p.y)
                .unwrap_or(d_rect.top());
            if click_y <= d_rect.center().y + 3.0 {
                new_freq = Some(freq_hz.saturating_add(step));
            } else {
                new_freq = Some(freq_hz.saturating_sub(step));
            }
        } else if resp.secondary_clicked() {
            new_freq = Some(freq_hz.saturating_sub(step));
        } else if resp.middle_clicked() {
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
            FontId::new(font_sz, FontFamily::Monospace),
            color,
        );

        x += digit_w;

        if idx == 0 || idx == 3 || idx == 6 {
            let dot_rect =
                Rect::from_min_size(Pos2::new(x, outer_rect.top()), egui::vec2(dot_w, total_h));
            ui.painter().text(
                Pos2::new(dot_rect.center().x, outer_rect.bottom() - (if compact { 6.0 } else { 8.0 })),
                Align2::CENTER_CENTER,
                ".",
                FontId::new(font_sz - 1.5, FontFamily::Monospace),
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

fn render_snr_meter(ui: &mut Ui, snr_db: f32, peak_db: f32, w: f32, h: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());

    ui.painter().text(
        Pos2::new(rect.left() + 2.0, rect.top() + 7.5),
        Align2::LEFT_CENTER,
        "SNR",
        FontId::new(10.0, FontFamily::Proportional),
        theme::TEXT_MUTED,
    );
    ui.painter().text(
        Pos2::new(rect.right() - 2.0, rect.top() + 7.5),
        Align2::RIGHT_CENTER,
        format!("{snr_db:4.1} dB"),
        FontId::new(10.5, FontFamily::Monospace),
        theme::TEXT_PRIMARY,
    );

    let bar_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 2.0, rect.top() + 16.5),
        Pos2::new(rect.right() - 2.0, rect.bottom() - 3.0),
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
        let fill_w = (bar_rect.width() - 2.0).max(0.0) * frac;
        let fill_rect = Rect::from_min_size(
            Pos2::new(bar_rect.left() + 1.0, bar_rect.top() + 1.0),
            egui::vec2(fill_w, (bar_rect.height() - 2.0).max(1.0)),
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
        let px = bar_rect.left() + 1.0 + (bar_rect.width() - 2.0).max(0.0) * peak_frac;
        ui.painter().line_segment(
            [
                Pos2::new(px, bar_rect.top() + 1.0),
                Pos2::new(px, bar_rect.bottom() - 1.0),
            ],
            Stroke::new(1.5, theme::WARN_AMBER),
        );
    }
}

/// Parses direct frequency strings such as `"100.1"`, `"100.1M"`, `"145.800 MHz"`, `"7074k"`, `"433920000"`.
pub fn parse_flexible_freq(raw: &str) -> Option<u64> {
    let s = raw.trim().to_lowercase().replace([' ', '_'], "");
    if s.is_empty() {
        return None;
    }
    let (num_part, mult) = if let Some(n) = s.strip_suffix("ghz").or_else(|| s.strip_suffix('g')) {
        (n, 1_000_000_000.0)
    } else if let Some(n) = s.strip_suffix("mhz").or_else(|| s.strip_suffix('m')) {
        (n, 1_000_000.0)
    } else if let Some(n) = s.strip_suffix("khz").or_else(|| s.strip_suffix('k')) {
        (n, 1_000.0)
    } else if let Some(n) = s.strip_suffix("hz") {
        (n, 1.0)
    } else {
        let v: f64 = s.replace(',', ".").parse().ok()?;
        if v < 30_000.0 {
            return Some((v * 1_000_000.0).round() as u64);
        } else {
            return Some(v.round() as u64);
        }
    };
    let val: f64 = num_part.replace(',', ".").parse().ok()?;
    if !val.is_finite() || val <= 0.0 {
        return None;
    }
    Some((val * mult).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_mouse_wheel_notch_steps_vfo_digit_by_exact_one() {
        let ctx = egui::Context::default();
        let mut state = TopBarState::default();
        let mut sidebar_open = true;
        let mut freq_hz: u64 = 105_965_000;

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
        let mut run_bar = |ctx: &egui::Context,
                           state: &mut TopBarState,
                           freq: u64,
                           time: f64,
                           events: Vec<egui::Event>|
         -> Option<u64> {
            let mut res = None;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    res = egui::Panel::top("sdrpp_top_toolbar")
                        .exact_size(46.0)
                        .show(ui, |ui| {
                            show_top_bar(
                                ui,
                                state,
                                &mut sidebar_open,
                                false,
                                false,
                                freq,
                                100_000,
                                0.0,
                                "USB: RTL-SDR",
                                2_400_000,
                                0.0,
                                false,
                                false,
                                false,
                                None,
                            )
                        })
                        .inner
                        .new_vfo_freq_hz;
                },
            );
            out.textures_delta.clear();
            res
        };

        let mut t = 1.0f64;
        let _ = run_bar(&ctx, &mut state, freq_hz, t, vec![]);

        // Find exact x coordinate that steps the 1 MHz digit ('5' in 0.105.965.000, step = 1_000_000)
        let mut target_pos = None;
        for probe_x in (90..320).step_by(4) {
            let p = egui::pos2(probe_x as f32, 23.0);
            let mut probe_state = TopBarState::default();
            t += 0.1;
            let _ = run_bar(
                &ctx,
                &mut probe_state,
                105_965_000,
                t,
                vec![egui::Event::PointerMoved(p)],
            );
            t += 0.1;
            let probe_res = run_bar(
                &ctx,
                &mut probe_state,
                105_965_000,
                t,
                vec![
                    egui::Event::PointerMoved(p),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, 120.0),
                        modifiers: egui::Modifiers::NONE,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                    },
                ],
            );
            if probe_res == Some(106_965_000) {
                target_pos = Some(p);
                break;
            }
        }
        let target_pos = target_pos.expect("located 1 MHz VFO digit rect");

        // Prime hover on target_pos
        t += 0.5;
        let _ = run_bar(
            &ctx,
            &mut state,
            freq_hz,
            t,
            vec![egui::Event::PointerMoved(target_pos)],
        );
        let t_base = t + 1.0;

        // 1) Fire ONE standard 120 px mouse wheel notch UP, followed by 10 animation frames of egui decay:
        //    Frequency must change by EXACTLY +1_000_000 Hz (105.965 -> 106.965 MHz), never multiple digits!
        for frame in 0..10 {
            let mut events = vec![egui::Event::PointerMoved(target_pos)];
            if frame == 0 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, 120.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                });
            }
            if let Some(f) =
                run_bar(&ctx, &mut state, freq_hz, t_base + frame as f64 * 0.016, events)
            {
                freq_hz = f;
            }
        }
        assert_eq!(
            freq_hz, 106_965_000,
            "one 120px wheel notch must increment digit by exact 1 (not multiple frames)"
        );

        // 2) Fire ONE Firefox-style 3-line wheel notch DOWN -> must decrement by exact 1 (106.965 -> 105.965 MHz)
        if let Some(f) = run_bar(
            &ctx,
            &mut state,
            freq_hz,
            t_base + 0.5,
            vec![
                egui::Event::PointerMoved(target_pos),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -3.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
            ],
        ) {
            freq_hz = f;
        }
        assert_eq!(
            freq_hz, 105_965_000,
            "one 3-line wheel notch down must decrement digit by exact 1"
        );

        // 3) High-resolution mouse splitting 1 physical detent into three 40px events within 22 ms -> exact +1!
        for dt in [0.0, 0.010, 0.022] {
            if let Some(f) = run_bar(
                &ctx,
                &mut state,
                freq_hz,
                t_base + 1.0 + dt,
                vec![
                    egui::Event::PointerMoved(target_pos),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, 40.0),
                        modifiers: egui::Modifiers::NONE,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                    },
                ],
            ) {
                freq_hz = f;
            }
        }
        assert_eq!(
            freq_hz, 106_965_000,
            "high-res sub-detent burst within 22ms must coalesce into exact +1 digit"
        );
    }
}
