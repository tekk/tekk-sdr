//! SDR++-styled **`HF Digital`** sidebar module & detachable colored WSJT-X / PSK / VARA / FreeDV RADE terminal.

use egui::{
    text::LayoutJob, Color32, Context, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke,
    TextFormat, TextWrapMode, Ui,
};

use crate::dsp::demod::DemodMode;
use crate::dsp::hf_digital::vara::VaraModeProfile;
use crate::dsp::hf_digital::{HfDigiMode, HfDigiOutputFormat, HfDigitalEngine};
use crate::theme;
use crate::ui::icons::{self, IconGlyph};

#[derive(Default)]
pub struct HfDigiUiActions {
    pub toggle_hf_digi: bool,
    pub tune_preset: Option<(u64, DemodMode, f32)>,
    pub run_self_test: bool,
    pub export_spots: bool,
}

impl HfDigiUiActions {
    pub fn merge(&mut self, other: HfDigiUiActions) {
        self.toggle_hf_digi |= other.toggle_hf_digi;
        if other.tune_preset.is_some() {
            self.tune_preset = other.tune_preset;
        }
        self.run_self_test |= other.run_self_test;
        self.export_spots |= other.export_spots;
    }
}

pub fn render_hf_digital_sidebar_section(
    ui: &mut Ui,
    eng: &mut HfDigitalEngine,
) -> HfDigiUiActions {
    let mut actions = HfDigiUiActions::default();

    // 1. Header bar: Play/Stop + status badge + spot count + Test + Detach window
    ui.horizontal(|ui| {
        let play_tip = if eng.running {
            "Stop HF Digital decoder"
        } else {
            "Start HF Digital decoder (WSJT-X / PSK / RADE / VARA)"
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
            actions.toggle_hf_digi = true;
        }

        let (status_txt, status_col) = if !eng.running {
            ("- Idle".to_string(), theme::TEXT_MUTED)
        } else if eng.settings.mode.is_rade() && eng.rade.telemetry.synced {
            (
                format!(
                    "● {} {:+.1}dB",
                    eng.settings.mode.badge(),
                    eng.rade.telemetry.snr_db
                ),
                theme::PLAY_GREEN,
            )
        } else if let Some((el, per)) = eng.slot_progress_secs() {
            (
                format!("● {} {:.0}/{:.0}s", eng.settings.mode.badge(), el, per),
                theme::PLAY_GREEN,
            )
        } else {
            (
                format!("● {} LIVE", eng.settings.mode.badge()),
                theme::PLAY_GREEN,
            )
        };
        ui.label(
            RichText::new(status_txt)
                .small()
                .strong()
                .monospace()
                .color(status_col),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let det_tip = if eng.settings.terminal_detached {
                "Dock HF Digital terminal back into sidebar"
            } else {
                "Detach floating HF Digital Band Activity window"
            };
            if icons::icon_button(
                ui,
                if eng.settings.terminal_detached {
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
                eng.settings.terminal_detached = !eng.settings.terminal_detached;
            }

            if ui
                .small_button("Test")
                .on_hover_text(
                    "Synthesize and decode a real RF/audio waveform of the selected HF Digital mode (with live RADE speech audio)",
                )
                .clicked()
            {
                actions.run_self_test = true;
            }
        });
    });

    // 2. Mode selector dropdown (24 modes across WSJT-X, PSK, FreeDV RADE v1/v2, and VARA HF/FM)
    ui.horizontal(|ui| {
        ui.label("Mode");
        egui::ComboBox::from_id_salt("hf_digi_mode_combo")
            .width((ui.available_width() - 4.0).max(120.0))
            .selected_text(eng.settings.mode.label())
            .show_ui(ui, |ui| {
                ui.label(RichText::new("WSJT-X Weak-Signal Suite").small().strong().color(theme::ACCENT_CYAN));
                for m in [
                    HfDigiMode::Ft8,
                    HfDigiMode::Ft4,
                    HfDigiMode::Wspr,
                    HfDigiMode::Jt65,
                    HfDigiMode::Jt9,
                    HfDigiMode::Jt4,
                    HfDigiMode::Q65,
                    HfDigiMode::Msk144,
                    HfDigiMode::Fst4,
                    HfDigiMode::Fst4w,
                    HfDigiMode::SuperFox,
                    HfDigiMode::Echo,
                    HfDigiMode::FreqCal,
                ] {
                    ui.selectable_value(&mut eng.settings.mode, m, m.label());
                }
                ui.separator();
                ui.label(RichText::new("PSK Conversational (Varicode)").small().strong().color(theme::ACCENT_CYAN));
                for m in [
                    HfDigiMode::Bpsk31,
                    HfDigiMode::Bpsk63,
                    HfDigiMode::Bpsk125,
                    HfDigiMode::Bpsk250,
                    HfDigiMode::Qpsk31,
                    HfDigiMode::Qpsk63,
                    HfDigiMode::Qpsk125,
                ] {
                    ui.selectable_value(&mut eng.settings.mode, m, m.label());
                }
                ui.separator();
                ui.label(RichText::new("FreeDV RADE Digital Voice").small().strong().color(theme::ACCENT_CYAN));
                for m in [HfDigiMode::RadeV2, HfDigiMode::RadeV1] {
                    ui.selectable_value(&mut eng.settings.mode, m, m.label());
                }
                ui.separator();
                ui.label(RichText::new("VARA High-Speed OFDM").small().strong().color(theme::ACCENT_CYAN));
                for m in [HfDigiMode::VaraHf, HfDigiMode::VaraFm] {
                    ui.selectable_value(&mut eng.settings.mode, m, m.label());
                }
            });
    });

    // 3. One-click official IARU / FreeDV / WSPR / Winlink Band Dial Presets
    let presets = eng.settings.mode.verified_band_presets();
    if !presets.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new("Dial:").small().color(theme::TEXT_MUTED));
            for &(band_lbl, hz, dmode, bw) in presets {
                if ui
                    .small_button(band_lbl)
                    .on_hover_text(format!(
                        "Tune {:.4} MHz ({}) & start {} decoder",
                        hz as f64 / 1_000_000.0,
                        dmode.label(),
                        eng.settings.mode.badge()
                    ))
                    .clicked()
                {
                    actions.tune_preset = Some((hz, dmode, bw));
                }
            }
        });
    }

    // 4. Mode-family specific live controls & telemetry cards
    if eng.settings.mode.as_psk().is_some() {
        ui.horizontal(|ui| {
            ui.label("AF Tone");
            ui.add(
                egui::Slider::new(&mut eng.settings.psk_af_hz, 300.0..=2700.0)
                    .step_by(1.0)
                    .suffix(" Hz"),
            );
        });
        egui::Frame::new()
            .fill(Color32::from_rgb(11, 14, 18))
            .stroke(Stroke::new(
                1.0,
                if eng.psk_primary.synced {
                    theme::PLAY_GREEN
                } else {
                    theme::BORDER_SUBTLE
                },
            ))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(6, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "AFC {:.1} Hz · SNR {:+.1} dB",
                            eng.psk_primary.tracked_af_hz, eng.psk_primary.snr_db
                        ))
                        .small()
                        .monospace()
                        .color(theme::ACCENT_CYAN),
                    );
                });
                let rx_txt = if eng.psk_primary.live_text.is_empty() {
                    "Waiting for Varicode phase reversals..."
                } else {
                    eng.psk_primary.live_text.as_str()
                };
                egui::ScrollArea::vertical()
                    .id_salt("psk_live_rx_scroll")
                    .max_height(64.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(rx_txt)
                                .monospace()
                                .size(11.0)
                                .color(if eng.psk_primary.live_text.is_empty() {
                                    theme::TEXT_MUTED
                                } else {
                                    Color32::from_rgb(220, 245, 225)
                                }),
                        );
                    });
            });
    } else if eng.settings.mode.is_rade() {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut eng.settings.listen_rade_voice, "Listen RADE Voice")
                .on_hover_text(
                    "Synthesize live 48 kHz FreeDV RADE speech to WebAudio and silence raw OFDM modem noise",
                );
            ui.checkbox(&mut eng.settings.rade_ssb_fallback, "SSB Fallback")
                .on_hover_text("Pass analog SSB audio when no RADE OFDM signal is present");
        });
        let rt = &eng.rade.telemetry;
        egui::Frame::new()
            .fill(Color32::from_rgb(13, 18, 22))
            .stroke(Stroke::new(
                1.0,
                if rt.synced {
                    theme::PLAY_GREEN
                } else {
                    theme::BORDER_SUBTLE
                },
            ))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(7, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let ver_lbl = if eng.settings.mode == HfDigiMode::RadeV2 {
                    "RADE v2 (820 Hz · 14-carr Pilotless)"
                } else {
                    "RADE v1 (1500 Hz · 30-carr Pilot)"
                };
                ui.label(
                    RichText::new(if rt.synced {
                        format!("● {ver_lbl}")
                    } else {
                        format!("○ {ver_lbl}")
                    })
                    .small()
                    .strong()
                    .color(if rt.synced {
                        theme::PLAY_GREEN
                    } else {
                        theme::TEXT_MUTED
                    }),
                );
                let eoo = if rt.eoo_callsign.is_empty() {
                    "---"
                } else {
                    rt.eoo_callsign.as_str()
                };
                ui.label(
                    RichText::new(format!(
                        "DE {eoo} · SNR {:+.1} dB · CFO {:+.1} Hz · PAPR {:.1} dB",
                        rt.snr_db, rt.cfo_hz, rt.papr_db
                    ))
                    .small()
                    .monospace()
                    .color(theme::ACCENT_CYAN),
                );
            });
    } else if eng.settings.mode.is_vara() {
        if eng.settings.mode == HfDigiMode::VaraHf {
            ui.horizontal(|ui| {
                ui.label("BW");
                egui::ComboBox::from_id_salt("vara_bw_combo")
                    .selected_text(eng.settings.vara_profile.badge())
                    .show_ui(ui, |ui| {
                        for p in [
                            VaraModeProfile::Auto,
                            VaraModeProfile::Hf500,
                            VaraModeProfile::Hf2300,
                            VaraModeProfile::Hf2750,
                        ] {
                            ui.selectable_value(&mut eng.settings.vara_profile, p, p.label());
                        }
                    });
                ui.label("Call");
                ui.add(
                    egui::TextEdit::singleline(&mut eng.settings.vara_watch_call)
                        .hint_text("OM7TEK")
                        .desired_width(68.0),
                )
                .on_hover_text("Callsign matched against VARA's 24-bit Connect-Request tone hash");
            });
        }
        let vt = &eng.vara.telemetry;
        egui::Frame::new()
            .fill(Color32::from_rgb(13, 17, 22))
            .stroke(Stroke::new(
                1.0,
                if vt.synced {
                    theme::PLAY_GREEN
                } else {
                    theme::BORDER_SUBTLE
                },
            ))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(7, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let hdr = if vt.synced {
                    format!(
                        "● {} · SL{} {} ({} bps)",
                        vt.detected_profile
                            .map(|p| p.badge())
                            .unwrap_or("VARA"),
                        vt.speed_level,
                        vt.constellation,
                        vt.est_bps
                    )
                } else {
                    "○ VARA OFDM / Link Monitor (Clean-Room PHY)".to_string()
                };
                ui.label(
                    RichText::new(hdr).small().strong().color(if vt.synced {
                        theme::PLAY_GREEN
                    } else {
                        theme::TEXT_MUTED
                    }),
                );
                if !vt.call_hash_hex.is_empty() || vt.bursts_decoded > 0 {
                    let call_info = if !vt.matched_callsign.is_empty() {
                        format!("TO {} ({})", vt.matched_callsign, vt.call_hash_hex)
                    } else if !vt.call_hash_hex.is_empty() {
                        format!("HASH {}", vt.call_hash_hex)
                    } else {
                        format!("{} carr", vt.active_carriers)
                    };
                    ui.label(
                        RichText::new(format!(
                            "{} · {call_info} · SNR {:+.1} dB",
                            vt.last_frame_kind, vt.snr_db
                        ))
                        .small()
                        .monospace()
                        .color(theme::ACCENT_CYAN),
                    );
                }
            });
    }

    ui.add_space(3.0);

    // 5. Filter + Format + Clear + Export toolbar
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut eng.settings.filter_query)
                .hint_text("Filter call / grid / CQ...")
                .desired_width((ui.available_width() - 122.0).max(64.0)),
        );
        egui::ComboBox::from_id_salt("hf_digi_fmt")
            .width(56.0)
            .selected_text(match eng.settings.output_format {
                HfDigiOutputFormat::WsjtxColored => "ALL",
                HfDigiOutputFormat::JsonLines => "JSON",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut eng.settings.output_format,
                    HfDigiOutputFormat::WsjtxColored,
                    HfDigiOutputFormat::WsjtxColored.label(),
                );
                ui.selectable_value(
                    &mut eng.settings.output_format,
                    HfDigiOutputFormat::JsonLines,
                    HfDigiOutputFormat::JsonLines.label(),
                );
            });
        if ui
            .small_button("CLR")
            .on_hover_text("Clear decoded HF Digital spots")
            .clicked()
        {
            eng.clear_all();
        }
        if ui
            .add_enabled(!eng.spots.is_empty(), egui::Button::new("Save").small())
            .on_hover_text("Download decoded spots (ALL.TXT / .jsonl)")
            .clicked()
        {
            actions.export_spots = true;
        }
    });

    // 6. Docked Band Activity colored terminal (hidden when detached into floating window)
    if !eng.settings.terminal_detached {
        render_hf_digital_terminal_contents(ui, "hf_digi_docked_scroll", eng, 148.0, 196.0);
    } else {
        ui.label(
            RichText::new(format!(
                "Band Activity detached ({} spots decoded)",
                eng.total_decoded
            ))
            .small()
            .color(theme::TEXT_MUTED),
        );
    }

    actions
}

/// Renders the colorized WSJT-X `Band Activity` / PSK / RADE / VARA terminal buffer.
pub fn render_hf_digital_terminal_contents(
    ui: &mut Ui,
    id_salt: &str,
    eng: &HfDigitalEngine,
    min_height: f32,
    max_height: f32,
) {
    let filter_lc = eng.settings.filter_query.trim().to_ascii_lowercase();
    let out_fmt = eng.settings.output_format;
    let font_id = FontId::new(11.0, FontFamily::Monospace);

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
                .stick_to_bottom(eng.settings.auto_scroll)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;

                    if eng.spots.is_empty() {
                        ui.label(
                            RichText::new(
                                "UTC     dB   DT   Freq  Mode    Message\n--------------------------------------------------\nPress Play (or click Test) to decode HF Digital signals.",
                            )
                            .font(font_id)
                            .color(theme::TEXT_MUTED),
                        );
                        return;
                    }

                    for sp in &eng.spots {
                        if !sp.matches_filter(&filter_lc) {
                            continue;
                        }
                        if out_fmt == HfDigiOutputFormat::JsonLines {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(sp.to_json_line())
                                        .font(font_id.clone())
                                        .color(Color32::from_rgb(190, 215, 235)),
                                )
                                .selectable(true)
                                .wrap_mode(TextWrapMode::Extend),
                            );
                            continue;
                        }

                        let mut job = LayoutJob::default();
                        job.wrap.max_width = f32::INFINITY;

                        let compact_t = sp.utc_hms.replace(':', "");
                        let t6 = if compact_t.len() >= 6 {
                            &compact_t[compact_t.len() - 6..]
                        } else {
                            compact_t.as_str()
                        };
                        job.append(
                            &format!("{t6:<6} "),
                            0.0,
                            TextFormat {
                                font_id: font_id.clone(),
                                color: Color32::from_rgb(138, 150, 165),
                                ..Default::default()
                            },
                        );

                        let snr_col = if sp.snr_db >= 0 {
                            theme::PLAY_GREEN
                        } else if sp.snr_db >= -12 {
                            Color32::from_rgb(245, 190, 65)
                        } else {
                            Color32::from_rgb(175, 195, 215)
                        };
                        job.append(
                            &format!("{:>+3} ", sp.snr_db),
                            0.0,
                            TextFormat {
                                font_id: font_id.clone(),
                                color: snr_col,
                                ..Default::default()
                            },
                        );

                        job.append(
                            &format!("{:>+4.1} {:>4.0} ", sp.dt_sec, sp.af_hz),
                            0.0,
                            TextFormat {
                                font_id: font_id.clone(),
                                color: Color32::from_rgb(165, 178, 192),
                                ..Default::default()
                            },
                        );

                        job.append(
                            &format!("{:<7} ", sp.mode_badge),
                            0.0,
                            TextFormat {
                                font_id: font_id.clone(),
                                color: theme::ACCENT_CYAN,
                                ..Default::default()
                            },
                        );

                        let msg_col = if sp.is_cq() {
                            Color32::from_rgb(86, 232, 126) // WSJT-X green CQ highlight
                        } else if sp.is_73() {
                            Color32::from_rgb(112, 214, 245)
                        } else {
                            Color32::from_rgb(236, 240, 245)
                        };
                        job.append(
                            &sp.message,
                            0.0,
                            TextFormat {
                                font_id: font_id.clone(),
                                color: msg_col,
                                ..Default::default()
                            },
                        );

                        ui.add(
                            egui::Label::new(job)
                                .selectable(true)
                                .wrap_mode(TextWrapMode::Extend),
                        );
                    }
                });
        });
}

/// Renders the detached floating **HF Digital — Band Activity** terminal window when popped out.
pub fn show_detached_hf_digital_window(
    ctx: &Context,
    eng: &mut HfDigitalEngine,
) -> HfDigiUiActions {
    let mut actions = HfDigiUiActions::default();
    if !eng.settings.terminal_detached {
        return actions;
    }

    let mut open = true;
    egui::Window::new("HF Digital — WSJT-X / PSK / RADE / VARA Band Activity")
        .id(egui::Id::unique("hf_digi_floating_window"))
        .open(&mut open)
        .default_size(egui::vec2(590.0, 360.0))
        .min_size(egui::vec2(380.0, 220.0))
        .resizable(true)
        .show(ctx, |ui| {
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
                    actions.toggle_hf_digi = true;
                }
                ui.label(
                    RichText::new(format!(
                        "{} · {} spots",
                        eng.settings.mode.label(),
                        eng.total_decoded
                    ))
                    .small()
                    .strong()
                    .color(theme::ACCENT_CYAN),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Dock").clicked() {
                        eng.settings.terminal_detached = false;
                    }
                    if ui.small_button("Test").clicked() {
                        actions.run_self_test = true;
                    }
                    if ui.small_button("Clear").clicked() {
                        eng.clear_all();
                    }
                    ui.checkbox(&mut eng.settings.auto_scroll, "Follow");
                });
            });
            ui.separator();
            let avail_h = (ui.available_height() - 6.0).max(120.0);
            render_hf_digital_terminal_contents(
                ui,
                "hf_digi_detached_scroll",
                eng,
                avail_h,
                avail_h,
            );
        });

    if !open {
        eng.settings.terminal_detached = false;
    }
    actions
}
