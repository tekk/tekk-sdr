//! Docked sidebar & floating detachable `"Debug Log"` console for TekkSDR.
//!
//! Displays live timestamped USB / Network / Audio / DSP diagnostic events with level
//! and substring filtering, transport throughput summary, one-click `Copy Report`,
//! and `.log` file download.

use egui::{Color32, CornerRadius, RichText, Stroke, Ui};

use crate::debug_log::{self, DebugLevel, DebugLogEntry, DebugLogSettings};
use crate::hardware::js_bridge;
use crate::theme;
use crate::ui::icons::{self, IconGlyph};

#[derive(Default, Clone, Copy)]
pub struct DebugLogUiActions {
    pub copy_report: bool,
    pub download_log: bool,
}

impl DebugLogUiActions {
    pub fn merge(&mut self, other: Self) {
        self.copy_report |= other.copy_report;
        self.download_log |= other.download_log;
    }
}

fn level_color(level: DebugLevel) -> Color32 {
    match level {
        DebugLevel::Error => Color32::from_rgb(245, 110, 115),
        DebugLevel::Warn => theme::WARN_AMBER,
        DebugLevel::Info => Color32::from_rgb(220, 230, 242),
        DebugLevel::Debug => Color32::from_rgb(138, 152, 170),
    }
}

fn subsystem_color(sub: &str) -> Color32 {
    if sub.eq_ignore_ascii_case("SDRplay")
        || sub.eq_ignore_ascii_case("Airspy")
        || sub.eq_ignore_ascii_case("RTL-SDR")
        || sub.eq_ignore_ascii_case("RX-888")
    {
        Color32::from_rgb(126, 224, 156)
    } else if sub.eq_ignore_ascii_case("WebUSB") {
        theme::ACCENT_CYAN
    } else if sub.eq_ignore_ascii_case("Network") || sub.eq_ignore_ascii_case("WS") {
        Color32::from_rgb(165, 184, 255)
    } else if sub.eq_ignore_ascii_case("Audio") {
        Color32::from_rgb(235, 195, 115)
    } else {
        theme::TEXT_MUTED
    }
}

pub fn show_debug_log_sidebar_section(
    ui: &mut Ui,
    settings: &mut DebugLogSettings,
    transport_label: &str,
    bytes_per_sec: f64,
) -> DebugLogUiActions {
    let mut act = DebugLogUiActions::default();
    let (total_count, warn_count, err_count) = debug_log::counts();

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{total_count} lines"))
                .small()
                .monospace()
                .color(theme::TEXT_MUTED),
        );
        if warn_count > 0 {
            ui.label(
                RichText::new(format!("WRN:{warn_count}"))
                    .small()
                    .monospace()
                    .color(theme::WARN_AMBER),
            );
        }
        if err_count > 0 {
            ui.label(
                RichText::new(format!("ERR:{err_count}"))
                    .small()
                    .monospace()
                    .strong()
                    .color(theme::STOP_RED),
            );
        }
        if bytes_per_sec > 1.0 {
            ui.label(
                RichText::new(format!("{:.2} MB/s", bytes_per_sec / (1024.0 * 1024.0)))
                    .small()
                    .monospace()
                    .color(theme::PLAY_GREEN),
            );
        }
    });

    if settings.detached {
        egui::Frame::new()
            .fill(Color32::from_rgb(14, 18, 23))
            .stroke(Stroke::new(1.0, theme::ACCENT_BLUE))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Floating Debug Log window active")
                            .small()
                            .color(theme::ACCENT_CYAN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::icon_text_button(ui, IconGlyph::Dock, "Dock", true, true)
                            .clicked()
                        {
                            settings.detached = false;
                        }
                    });
                });
            });
        return act;
    }

    render_debug_log_contents(
        ui,
        settings,
        transport_label,
        bytes_per_sec,
        210.0,
        false,
        &mut act,
    );
    act
}

pub fn show_detached_debug_log_window(
    ctx: &egui::Context,
    settings: &mut DebugLogSettings,
    transport_label: &str,
    bytes_per_sec: f64,
) -> DebugLogUiActions {
    let mut act = DebugLogUiActions::default();
    if !settings.detached {
        return act;
    }

    let win_frame = egui::Frame::new()
        .fill(Color32::from_rgb(15, 18, 22))
        .stroke(Stroke::new(1.2, theme::ACCENT_BLUE))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(10, 8));

    let mut open = settings.detached;
    egui::Window::new("TekkSDR - Debug Log")
        .id(egui::Id::unique("tekksdr_detached_debug_log"))
        .open(&mut open)
        .default_size(egui::vec2(720.0, 380.0))
        .min_size(egui::vec2(400.0, 220.0))
        .resizable(true)
        .collapsible(true)
        .frame(win_frame)
        .show(ctx, |ui| {
            let avail_h = (ui.available_height() - 62.0).max(150.0);
            render_debug_log_contents(
                ui,
                settings,
                transport_label,
                bytes_per_sec,
                avail_h,
                true,
                &mut act,
            );
        });
    if !open {
        settings.detached = false;
    }
    act
}

fn render_debug_log_contents(
    ui: &mut Ui,
    settings: &mut DebugLogSettings,
    transport_label: &str,
    bytes_per_sec: f64,
    scroll_height: f32,
    in_floating_window: bool,
    act: &mut DebugLogUiActions,
) {
    // Row 1: Level filters + USB trace toggle
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for lvl in DebugLevel::ALL {
            let selected = settings.min_level == lvl;
            if ui
                .selectable_label(
                    selected,
                    RichText::new(lvl.filter_label()).small().monospace(),
                )
                .clicked()
            {
                settings.min_level = lvl;
            }
        }
        if ui
            .checkbox(
                &mut settings.verbose_usb_transfers,
                RichText::new("USB Ctrl").small(),
            )
            .on_hover_text("Log individual WebUSB vendor control transfers (req/wValue/wIndex)")
            .changed()
        {
            js_bridge::js_set_usb_verbose_trace(settings.verbose_usb_transfers);
        }
    });

    // Row 2: Action buttons + Auto-scroll + Dock/Detach
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui
            .small_button("Copy Report")
            .on_hover_text("Copy diagnostic report (telemetry + environment + logs) to clipboard")
            .clicked()
        {
            act.copy_report = true;
        }
        if ui
            .small_button("Save .log")
            .on_hover_text("Download full diagnostic report as a .log text file")
            .clicked()
        {
            act.download_log = true;
        }
        if ui
            .small_button("CLR")
            .on_hover_text("Clear buffered log entries")
            .clicked()
        {
            debug_log::clear_entries();
        }
        ui.checkbox(&mut settings.auto_scroll, RichText::new("Follow").small());

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (glyph, btn_lbl) = if in_floating_window {
                (IconGlyph::Dock, "Dock")
            } else {
                (IconGlyph::Detach, "Detach")
            };
            if icons::icon_text_button(ui, glyph, btn_lbl, true, true)
                .on_hover_text(if in_floating_window {
                    "Dock Debug Log back into the left sidebar"
                } else {
                    "Pop out Debug Log into a resizable floating console window"
                })
                .clicked()
            {
                settings.detached = !in_floating_window;
            }
        });
    });

    // Row 3: Search filter + live transport summary
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut settings.filter_text)
                .hint_text("Filter (e.g. SDRplay, WebUSB, 0x41, err)...")
                .desired_width((ui.available_width() - if in_floating_window { 210.0 } else { 4.0 }).max(90.0)),
        );
        if in_floating_window {
            ui.label(
                RichText::new(format!(
                    "{} ({:.2} MB/s)",
                    transport_label,
                    bytes_per_sec / (1024.0 * 1024.0)
                ))
                .small()
                .monospace()
                .color(theme::ACCENT_CYAN),
            );
        }
    });

    let (entries, _, _, _) = debug_log::snapshot_entries();
    let needle = settings.filter_text.trim().to_ascii_lowercase();
    let filtered: Vec<&DebugLogEntry> = entries
        .iter()
        .filter(|e| e.matches_filter(settings.min_level, &needle))
        .collect();

    egui::Frame::new()
        .fill(Color32::from_rgb(10, 12, 15))
        .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(egui::Margin::symmetric(5, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let salt = if in_floating_window {
                "debug_log_scroll_floating"
            } else {
                "debug_log_scroll_docked"
            };
            egui::ScrollArea::both()
                .id_salt(salt)
                .auto_shrink([false, false])
                .stick_to_bottom(settings.auto_scroll)
                .min_scrolled_height(scroll_height)
                .max_height(scroll_height)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.5;
                    if filtered.is_empty() {
                        ui.label(
                            RichText::new("No matching log entries.")
                                .small()
                                .monospace()
                                .color(theme::TEXT_MUTED),
                        );
                    } else {
                        for entry in filtered {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                ui.label(
                                    RichText::new(&entry.timestamp)
                                        .monospace()
                                        .size(10.5)
                                        .color(Color32::from_rgb(112, 122, 136)),
                                );
                                ui.label(
                                    RichText::new(entry.level.short_tag())
                                        .monospace()
                                        .size(10.5)
                                        .strong()
                                        .color(level_color(entry.level)),
                                );
                                ui.label(
                                    RichText::new(format!("[{}]", entry.subsystem))
                                        .monospace()
                                        .size(10.5)
                                        .color(subsystem_color(&entry.subsystem)),
                                );
                                ui.label(
                                    RichText::new(&entry.message)
                                        .monospace()
                                        .size(10.5)
                                        .color(level_color(entry.level)),
                                );
                            });
                        }
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_docked_and_detached_debug_log_panels() {
        debug_log::record_entry(
            DebugLevel::Info,
            "SDRplay",
            "Active MSI2500-PPS RAM firmware detected",
        );
        debug_log::record_entry(
            DebugLevel::Debug,
            "WebUSB",
            "ctrlOut id=1 device req=0x41 val=0xd407 idx=0x0000 len=0 -> ok (0.4 ms)",
        );

        let ctx = egui::Context::default();
        let mut cfg = DebugLogSettings::default();

        let mut out1 = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = show_debug_log_sidebar_section(ui, &mut cfg, "WebUSB Bulk (RSP1A)", 8e6);
            });
        });
        out1.textures_delta.clear();

        cfg.detached = true;
        let mut out2 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = show_detached_debug_log_window(
                ui.ctx(),
                &mut cfg,
                "WebUSB Bulk (RSP1A)",
                8e6,
            );
        });
        out2.textures_delta.clear();
        assert!(cfg.detached);
    }
}
