use egui::{Color32, CornerRadius, RichText, Stroke, StrokeKind, Ui};
use serde::{Deserialize, Serialize};

use crate::audio::AudioOutputEngine;
use crate::colormaps::ColorMap;
use crate::debug_log::{self, DebugLogSettings};
use crate::dsp::agc::AgcMode;
use crate::dsp::deinvert::{DeinvertPreset, DeinvertQuality, VoiceDeinvertConfig};
use crate::dsp::demod::{DeemphasisMode, DemodConfig, DemodMode};
use crate::dsp::digital_voice::{DmrSlotFilter, DvProtocolFilter, DvStatusSnapshot};
use crate::dsp::fft::{FftWindow, SpectrumEngine};
use crate::dsp::hf_digital::HfDigitalEngine;
use crate::dsp::rds::{RdsCharset, RdsSnapshot};
use crate::dsp::rtl433::IsmDecoderEngine;
use crate::dsp::sstv::SstvDecoderEngine;
use crate::freq_manager::{FrequencyBookmark, FrequencyManagerState};
use crate::hardware::autodetect::{self, DetectedSdrDevice};
use crate::hardware::js_bridge;
use crate::hardware::network::{
    AddressSpaceKind, LocalNetworkPermState, WsIqFormat, WS_SAMPLE_RATES,
};
use crate::hardware::webusb::{
    airspy, airspyhf, bladerf, funcube, hackrf, limesdr, plutosdr, rtlsdr, rx888, sdrplay,
};
use crate::hardware::{HardwareController, SourceKind, SourceSettings};
use crate::recorder::{RecordMode, WavRecorder, WavSampleFormat};
use crate::theme::{self, sdrpp_module_section};
use crate::ui::debug_log_panel::{show_debug_log_sidebar_section, DebugLogUiActions};
use crate::ui::hf_digital_panel::{render_hf_digital_sidebar_section, HfDigiUiActions};
use crate::ui::icons::{self, IconGlyph};
use crate::ui::ism_terminal::{show_ism_sidebar_section, IsmUiActions};
use crate::ui::spectrum::DisplaySettings;
use crate::ui::sstv_panel::{render_sstv_sidebar_section, SstvUiActions, SstvUiState};

fn default_true_open() -> bool {
    true
}

/// Fixed 10-module open/closed collapse state in default SDR++ module order:
/// 1. Source, 2. Radio, 3. Audio, 4. Display, 5. Frequency Manager, 6. Recorder, 7. HF Digital, 8. SSTV, 9. ISM decode, 10. Debug Log.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidebarCollapseState {
    pub source_open: bool,
    pub radio_open: bool,
    pub audio_open: bool,
    pub display_open: bool,
    pub freq_mgr_open: bool,
    pub recorder_open: bool,
    #[serde(default = "default_true_open")]
    pub hf_digital_open: bool,
    #[serde(default = "default_true_open")]
    pub sstv_open: bool,
    #[serde(default = "default_true_open")]
    pub ism_decode_open: bool,
    #[serde(default = "default_true_open")]
    pub debug_log_open: bool,
}

impl Default for SidebarCollapseState {
    fn default() -> Self {
        Self {
            source_open: true,
            radio_open: true,
            audio_open: true,
            display_open: true,
            freq_mgr_open: true,
            recorder_open: true,
            hf_digital_open: true,
            sstv_open: true,
            ism_decode_open: true,
            debug_log_open: true,
        }
    }
}

#[derive(Default)]
pub struct SidebarActions {
    pub source_gain_changed: bool,
    pub auto_range_fft: bool,
    pub clear_fft_peaks: bool,
    pub reset_rds: bool,
    pub reset_dv: bool,
    pub test_dv_burst: bool,
    pub test_deinvert_burst: bool,
    pub close_mobile_drawer: bool,
    pub apply_bookmark: Option<FrequencyBookmark>,
    pub refresh_geo_frequencies: bool,
    pub start_recording: bool,
    pub stop_recording: bool,
    pub hf_digi: HfDigiUiActions,
    pub sstv: SstvUiActions,
    pub ism: IsmUiActions,
    pub debug_log: DebugLogUiActions,
}

#[allow(clippy::too_many_arguments)]
pub fn show_sidebar(
    ui: &mut Ui,
    collapse: &mut SidebarCollapseState,
    source_cfg: &mut SourceSettings,
    hardware: &HardwareController,
    demod_cfg: &mut DemodConfig,
    stereo_locked: bool,
    rds: &RdsSnapshot,
    dv: &DvStatusSnapshot,
    squelch_power_db: f32,
    audio: &mut AudioOutputEngine,
    display: &mut DisplaySettings,
    freq_mgr: &mut FrequencyManagerState,
    recorder: &mut WavRecorder,
    hf_digi: &mut HfDigitalEngine,
    sstv: &mut SstvDecoderEngine,
    sstv_ui: &mut SstvUiState,
    ism: &mut IsmDecoderEngine,
    debug_log_cfg: &mut DebugLogSettings,
    vfo_freq_hz: u64,
    is_mobile: bool,
    is_portrait: bool,
) -> SidebarActions {
    let mut actions = SidebarActions::default();

    if is_portrait {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("TekkSDR Controls")
                    .strong()
                    .color(theme::ACCENT_CYAN),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::icon_text_button(ui, IconGlyph::Cross, "Spectrum", false, true)
                    .clicked()
                {
                    actions.close_mobile_drawer = true;
                }
            });
        });
        ui.add_space(3.0);
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // ================================================================
            // 1. SOURCE (Fixed slot #1)
            // ================================================================
            sdrpp_module_section(ui, "mod_source", "Source", &mut collapse.source_open, |ui| {
                let is_running = hardware.is_running();
                let can_auto =
                    js_bridge::js_webusb_supported() || js_bridge::js_webhid_supported();

                ui.add_enabled_ui(!is_running, |ui| {
                    ui.horizontal(|ui| {
                        let combo_w = if can_auto {
                            (ui.available_width() - 48.0).max(110.0)
                        } else {
                            ui.available_width()
                        };
                        egui::ComboBox::from_id_salt("source_kind_combo")
                            .width(combo_w)
                            .selected_text(source_cfg.kind.label())
                            .show_ui(ui, |ui| {
                                for k in SourceKind::ALL {
                                    if ui
                                        .selectable_value(&mut source_cfg.kind, k, k.label())
                                        .changed()
                                    {
                                        source_cfg.sample_rate_hz = k.default_sample_rate_hz();
                                        hardware.on_source_kind_changed(k);
                                        let det = hardware
                                            .shared
                                            .borrow()
                                            .detected_for_kind(k)
                                            .cloned();
                                        if let Some(ref d) = det {
                                            autodetect::apply_detected_preset(source_cfg, d);
                                        }
                                    }
                                }
                            });
                        if can_auto
                            && ui
                                .button("Auto")
                                .on_hover_text(
                                    "Auto-detect any connected SDR receiver and apply its hardware presets",
                                )
                                .clicked()
                        {
                            hardware.auto_detect_usb_device();
                        }
                    });
                });

                ui.add_space(4.0);

                if source_cfg.kind.is_webusb() {
                    show_webusb_controls(ui, source_cfg, hardware, is_running, &mut actions);
                } else if source_cfg.kind.is_funcube_audio() {
                    show_funcube_audio_controls(ui, source_cfg, hardware, is_running, &mut actions);
                } else {
                    show_network_controls(ui, source_cfg, hardware, is_running);
                }

                ui.separator();
                if ui
                    .checkbox(&mut source_cfg.iq_invert, "IQ Invert")
                    .changed()
                {
                    actions.source_gain_changed = true;
                }

                // Connection / error status footer
                let hw = hardware.shared.borrow();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Status:").small().color(theme::TEXT_MUTED));
                    ui.label(
                        RichText::new(&hw.status_message)
                            .small()
                            .color(if hw.running {
                                theme::PLAY_GREEN
                            } else {
                                theme::TEXT_PRIMARY
                            }),
                    );
                });
                if hw.running {
                    ui.label(
                        RichText::new(format!("Transport: {}", hw.active_transport_label))
                            .small()
                            .color(theme::ACCENT_CYAN),
                    );
                }
                if let Some(err) = &hw.last_error {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(46, 20, 23))
                        .stroke(Stroke::new(1.0, theme::STOP_RED))
                        .corner_radius(CornerRadius::same(2))
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(err)
                                    .small()
                                    .color(Color32::from_rgb(245, 185, 188)),
                            );
                        });
                }
            });

            // ================================================================
            // 2. RADIO (Fixed slot #2)
            // ================================================================
            sdrpp_module_section(ui, "mod_radio", "Radio", &mut collapse.radio_open, |ui| {
                // 2-row SDR++ mode grid (WFM, NFM, AM, USB / LSB, CW, RAW)
                ui.columns(4, |cols| {
                    for (idx, mode) in [
                        DemodMode::Wfm,
                        DemodMode::Nfm,
                        DemodMode::Am,
                        DemodMode::Usb,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if cols[idx]
                            .selectable_label(demod_cfg.mode == mode, mode.label())
                            .clicked()
                            && demod_cfg.mode != mode
                        {
                            demod_cfg.mode = mode;
                            demod_cfg.bandwidth_hz = mode.default_bandwidth_hz();
                            demod_cfg.snap_interval_hz = mode.default_snap_hz();
                        }
                    }
                });
                ui.columns(4, |cols| {
                    for (idx, mode) in [
                        DemodMode::Lsb,
                        DemodMode::Cw,
                        DemodMode::Raw,
                        DemodMode::Dv,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if cols[idx]
                            .selectable_label(demod_cfg.mode == mode, mode.label())
                            .clicked()
                            && demod_cfg.mode != mode
                        {
                            demod_cfg.mode = mode;
                            demod_cfg.bandwidth_hz = mode.default_bandwidth_hz();
                            demod_cfg.snap_interval_hz = mode.default_snap_hz();
                        }
                    }
                });

                ui.add_space(4.0);
                let (min_bw, max_bw) = demod_cfg.mode.bandwidth_limits_hz();
                demod_cfg.bandwidth_hz = demod_cfg.bandwidth_hz.clamp(min_bw, max_bw);

                ui.horizontal(|ui| {
                    ui.label("Bandwidth");
                    ui.add(
                        egui::Slider::new(&mut demod_cfg.bandwidth_hz, min_bw..=max_bw)
                            .suffix(" Hz")
                            .logarithmic(max_bw / min_bw > 15.0),
                    );
                });

                ui.horizontal(|ui| {
                    ui.label("Snap Interval");
                    ui.add(
                        egui::DragValue::new(&mut demod_cfg.snap_interval_hz)
                            .speed(100.0)
                            .range(1..=1_000_000)
                            .suffix(" Hz"),
                    );
                });

                ui.horizontal(|ui| {
                    ui.checkbox(&mut demod_cfg.squelch_enabled, "Squelch");
                    ui.add_enabled(
                        demod_cfg.squelch_enabled,
                        egui::Slider::new(&mut demod_cfg.squelch_db, -110.0..=0.0).suffix(" dB"),
                    );
                });
                if demod_cfg.squelch_enabled {
                    ui.label(
                        RichText::new(format!("Channel level: {squelch_power_db:.1} dBFS"))
                            .small()
                            .color(theme::TEXT_MUTED),
                    );
                }

                ui.separator();

                match demod_cfg.mode {
                    DemodMode::Wfm => {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut demod_cfg.wfm_stereo, "Stereo");
                            if demod_cfg.wfm_stereo {
                                let (txt, col) = if stereo_locked {
                                    ("● PILOT 19k", theme::PLAY_GREEN)
                                } else {
                                    ("○ MONO", theme::TEXT_MUTED)
                                };
                                ui.label(RichText::new(txt).small().color(col));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("De-emphasis");
                            egui::ComboBox::from_id_salt("wfm_deemph")
                                .selected_text(demod_cfg.deemphasis.label())
                                .show_ui(ui, |ui| {
                                    for d in DeemphasisMode::ALL {
                                        ui.selectable_value(&mut demod_cfg.deemphasis, d, d.label());
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("RDS Charset");
                            egui::ComboBox::from_id_salt("wfm_rds_charset")
                                .selected_text(demod_cfg.rds_charset.label())
                                .show_ui(ui, |ui| {
                                    for cs in RdsCharset::ALL {
                                        ui.selectable_value(&mut demod_cfg.rds_charset, cs, cs.label());
                                    }
                                });
                        });

                        ui.add_space(4.0);
                        // Live IEC 62106 57 kHz RDS Decoder Panel
                        egui::Frame::new()
                            .fill(Color32::from_rgb(14, 18, 23))
                            .stroke(Stroke::new(
                                1.0,
                                if rds.synced {
                                    theme::ACCENT_BLUE
                                } else {
                                    theme::BORDER_SUBTLE
                                },
                            ))
                            .corner_radius(CornerRadius::same(3))
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (dot, col) = if rds.synced {
                                        ("● RDS 57k", theme::PLAY_GREEN)
                                    } else {
                                        ("○ RDS 57k", theme::TEXT_MUTED)
                                    };
                                    ui.label(RichText::new(dot).small().strong().color(col));
                                    if let Some(pi_hex) = rds.pi_hex() {
                                        ui.label(
                                            RichText::new(format!("PI:{pi_hex}"))
                                                .small()
                                                .monospace()
                                                .color(theme::ACCENT_CYAN),
                                        );
                                    }
                                    if !rds.detected_encoding.is_empty() {
                                        ui.label(
                                            RichText::new(rds.detected_encoding)
                                                .small()
                                                .monospace()
                                                .color(theme::TEXT_MUTED),
                                        );
                                    }
                                    if rds.tp {
                                        ui.label(RichText::new("TP").small().strong().color(theme::WARN_AMBER));
                                    }
                                    if rds.ta {
                                        ui.label(RichText::new("TA").small().strong().color(theme::STOP_RED));
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if rds.has_any_data() && ui.small_button("CLR").on_hover_text("Clear decoded RDS data").clicked() {
                                                actions.reset_rds = true;
                                            }
                                        },
                                    );
                                });

                                let active_ps = rds.display_ps();
                                let ps_display = if active_ps.trim().is_empty() {
                                    "--------"
                                } else {
                                    active_ps
                                };
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(ps_display)
                                            .font(egui::FontId::new(15.0, egui::FontFamily::Monospace))
                                            .strong()
                                            .color(if active_ps.trim().is_empty() {
                                                theme::TEXT_DIM_DIGIT
                                            } else {
                                                Color32::WHITE
                                            }),
                                    );
                                    if !rds.pty_label.is_empty() {
                                        ui.label(
                                            RichText::new(rds.pty_label)
                                                .small()
                                                .color(theme::ACCENT_CYAN),
                                        );
                                    }
                                });

                                if !rds.radiotext.is_empty() {
                                    ui.label(
                                        RichText::new(&rds.radiotext)
                                            .small()
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                }
                                if !rds.af_mhz.is_empty() {
                                    let af_str: Vec<String> = rds
                                        .af_mhz
                                        .iter()
                                        .take(6)
                                        .map(|f| format!("{f:.1}"))
                                        .collect();
                                    ui.label(
                                        RichText::new(format!("AF: {} MHz", af_str.join(", ")))
                                            .small()
                                            .color(theme::TEXT_MUTED),
                                    );
                                }
                            });
                    }
                    DemodMode::Nfm => {
                        ui.checkbox(&mut demod_cfg.nfm_deemphasis, "FM Audio De-emphasis");
                        render_voice_deinvert_controls(
                            ui,
                            &mut demod_cfg.deinvert,
                            &mut actions.test_deinvert_burst,
                        );
                    }
                    DemodMode::Am | DemodMode::Usb | DemodMode::Lsb => {
                        ui.horizontal(|ui| {
                            ui.label("AGC");
                            egui::ComboBox::from_id_salt("radio_agc_combo")
                                .selected_text(demod_cfg.agc_mode.label())
                                .show_ui(ui, |ui| {
                                    for m in AgcMode::ALL {
                                        ui.selectable_value(&mut demod_cfg.agc_mode, m, m.label());
                                    }
                                });
                        });
                        render_voice_deinvert_controls(
                            ui,
                            &mut demod_cfg.deinvert,
                            &mut actions.test_deinvert_burst,
                        );
                    }
                    DemodMode::Cw => {
                        ui.horizontal(|ui| {
                            ui.label("AGC");
                            egui::ComboBox::from_id_salt("cw_agc_combo")
                                .selected_text(demod_cfg.agc_mode.label())
                                .show_ui(ui, |ui| {
                                    for m in AgcMode::ALL {
                                        ui.selectable_value(&mut demod_cfg.agc_mode, m, m.label());
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("CW Tone");
                            ui.add(
                                egui::Slider::new(&mut demod_cfg.cw_tone_hz, 300.0..=1200.0)
                                    .suffix(" Hz"),
                            );
                        });
                    }
                    DemodMode::Raw => {
                        ui.label(
                            RichText::new("Direct I -> Left, Q -> Right stereo baseband passthrough")
                                .small()
                                .color(theme::TEXT_MUTED),
                        );
                    }
                    DemodMode::Dv => {
                        ui.horizontal(|ui| {
                            ui.label("Protocol");
                            egui::ComboBox::from_id_salt("dv_protocol_combo")
                                .width((ui.available_width() - 4.0).max(110.0))
                                .selected_text(demod_cfg.dv_protocol.label())
                                .show_ui(ui, |ui| {
                                    for p in DvProtocolFilter::ALL {
                                        ui.selectable_value(&mut demod_cfg.dv_protocol, p, p.label());
                                    }
                                });
                        });

                        if matches!(
                            demod_cfg.dv_protocol,
                            DvProtocolFilter::Auto | DvProtocolFilter::Dmr
                        ) {
                            ui.horizontal(|ui| {
                                ui.label("DMR Slot");
                                for sf in DmrSlotFilter::ALL {
                                    if ui
                                        .selectable_label(demod_cfg.dv_dmr_slot == sf, sf.label())
                                        .clicked()
                                    {
                                        demod_cfg.dv_dmr_slot = sf;
                                    }
                                }
                            });
                        }

                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(
                                &mut demod_cfg.dv_ams_analog_fallback,
                                "AMS Analog FM",
                            )
                            .on_hover_text(
                                "Automatic Mode Select: pass analog NFM voice when carrier is above squelch without digital sync",
                            );
                            ui.checkbox(&mut demod_cfg.dv_mute_encrypted, "Mute Encrypted")
                                .on_hover_text(
                                    "Automatically silence encrypted DMR / P25 / M17 streams while still displaying call metadata",
                                );
                        });

                        ui.add_space(4.0);
                        // Live Digital Voice (DMR / C4FM / D-STAR / P25 / NXDN / M17) Monitor Card
                        egui::Frame::new()
                            .fill(Color32::from_rgb(14, 18, 23))
                            .stroke(Stroke::new(
                                1.0,
                                if dv.synced {
                                    theme::PLAY_GREEN
                                } else {
                                    theme::BORDER_SUBTLE
                                },
                            ))
                            .corner_radius(CornerRadius::same(3))
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (dot_lbl, dot_col) = if dv.synced {
                                        let b = if dv.mode_badge.is_empty() {
                                            "DV LOCK"
                                        } else {
                                            dv.mode_badge.as_str()
                                        };
                                        (format!("● {b}"), theme::PLAY_GREEN)
                                    } else {
                                        (
                                            format!("○ DV ({})", demod_cfg.dv_protocol.short_name()),
                                            theme::TEXT_MUTED,
                                        )
                                    };
                                    ui.label(RichText::new(dot_lbl).small().strong().color(dot_col));

                                    if !dv.vocoder_badge.is_empty() {
                                        ui.label(
                                            RichText::new(&dv.vocoder_badge)
                                                .small()
                                                .monospace()
                                                .color(theme::ACCENT_CYAN),
                                        );
                                    }
                                    if dv.encrypted {
                                        ui.label(
                                            RichText::new("ENCRYPTED")
                                                .small()
                                                .strong()
                                                .color(theme::STOP_RED),
                                        );
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if (dv.voice_frames_decoded > 0
                                                || !dv.recent_calls.is_empty())
                                                && ui
                                                    .small_button("CLR")
                                                    .on_hover_text("Clear Digital Voice state & call log")
                                                    .clicked()
                                            {
                                                actions.reset_dv = true;
                                            }
                                            if ui
                                                .small_button("Test")
                                                .on_hover_text(
                                                    "Synthesize and decode a live 4-FSK / GMSK Digital Voice burst with audio",
                                                )
                                                .clicked()
                                            {
                                                actions.test_dv_burst = true;
                                            }
                                        },
                                    );
                                });

                                let src_disp = if dv.source_label.is_empty() {
                                    "--------"
                                } else {
                                    dv.source_label.as_str()
                                };
                                let dst_disp = if dv.target_label.is_empty() {
                                    "--------"
                                } else {
                                    dv.target_label.as_str()
                                };
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("SRC:").small().color(theme::TEXT_MUTED));
                                    ui.label(
                                        RichText::new(src_disp)
                                            .monospace()
                                            .strong()
                                            .color(if dv.source_label.is_empty() {
                                                theme::TEXT_DIM_DIGIT
                                            } else {
                                                Color32::WHITE
                                            }),
                                    );
                                    ui.label(RichText::new("->").small().color(theme::TEXT_MUTED));
                                    ui.label(
                                        RichText::new(dst_disp)
                                            .monospace()
                                            .strong()
                                            .color(if dv.target_label.is_empty() {
                                                theme::TEXT_DIM_DIGIT
                                            } else {
                                                theme::ACCENT_CYAN
                                            }),
                                    );
                                });

                                if !dv.channel_meta.is_empty() || dv.voice_frames_decoded > 0 {
                                    let meta = if dv.channel_meta.is_empty() {
                                        format!(
                                            "Frames: {} · BER {:.1}% · AFC {:+.0} Hz",
                                            dv.voice_frames_decoded,
                                            dv.last_ber_percent,
                                            dv.afc_offset_hz
                                        )
                                    } else {
                                        format!(
                                            "{} · {} vf · BER {:.1}%",
                                            dv.channel_meta,
                                            dv.voice_frames_decoded,
                                            dv.last_ber_percent
                                        )
                                    };
                                    ui.label(
                                        RichText::new(meta)
                                            .small()
                                            .monospace()
                                            .color(theme::TEXT_MUTED),
                                    );
                                }

                                if !dv.text_message.is_empty() {
                                    ui.label(
                                        RichText::new(format!("MSG: {}", dv.text_message))
                                            .small()
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                }

                                if !dv.recent_calls.is_empty() {
                                    ui.separator();
                                    ui.label(
                                        RichText::new("Recent Digital Voice Calls")
                                            .small()
                                            .color(theme::TEXT_MUTED),
                                    );
                                    egui::ScrollArea::vertical()
                                        .id_salt("dv_recent_calls_scroll")
                                        .max_height(88.0)
                                        .show(ui, |ui| {
                                            for c in dv.recent_calls.iter().take(10) {
                                                let enc_tag = if c.encrypted { " [ENC]" } else { "" };
                                                let line = format!(
                                                    "{:<6} {} -> {}{} ({}f)",
                                                    c.protocol.badge(),
                                                    c.source,
                                                    c.target,
                                                    enc_tag,
                                                    c.voice_frames
                                                );
                                                ui.label(
                                                    RichText::new(line)
                                                        .small()
                                                        .monospace()
                                                        .color(theme::TEXT_PRIMARY),
                                                );
                                            }
                                        });
                                }
                            });
                    }
                }
            });

            // ================================================================
            // 3. AUDIO (Fixed slot #3)
            // ================================================================
            sdrpp_module_section(ui, "mod_audio", "Audio", &mut collapse.audio_open, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Sink:");
                    ui.label(
                        RichText::new(format!(
                            "WebAudio {:.1} kHz - {}",
                            audio.sample_rate() / 1000.0,
                            audio.backend_status()
                        ))
                        .small()
                        .color(theme::ACCENT_CYAN),
                    );
                });

                ui.horizontal(|ui| {
                    if icons::speaker_button(ui, audio.settings.muted, egui::vec2(28.0, 20.0))
                        .on_hover_text(if audio.settings.muted {
                            "Unmute Audio"
                        } else {
                            "Mute Audio"
                        })
                        .clicked()
                    {
                        audio.settings.muted = !audio.settings.muted;
                    }
                    ui.add(
                        egui::Slider::new(&mut audio.settings.volume, 0.0..=1.0)
                            .text("Vol")
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                });

                draw_stereo_vu_bar(ui, "L", audio.rms_left);
                draw_stereo_vu_bar(ui, "R", audio.rms_right);
            });

            // ================================================================
            // 4. DISPLAY (Fixed slot #4)
            // ================================================================
            sdrpp_module_section(ui, "mod_display", "Display", &mut collapse.display_open, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut display.show_waterfall, "Show Waterfall");
                    ui.checkbox(&mut display.lock_center_tuning, "Center Tune");
                });

                ui.horizontal(|ui| {
                    ui.label("Zoom");
                    if ui
                        .add(egui::Slider::new(&mut display.zoom, 1.0..=32.0).logarithmic(true))
                        .changed()
                    {
                        let half = 0.5 / display.zoom;
                        display.zoom_center_norm = display.zoom_center_norm.clamp(half, 1.0 - half);
                    }
                    if display.zoom > 1.01 && ui.small_button("1x").clicked() {
                        display.zoom = 1.0;
                        display.zoom_center_norm = 0.5;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("FFT Rate");
                    ui.add(egui::Slider::new(&mut display.fft_rate_fps, 10..=120).suffix(" fps"));
                });

                ui.horizontal(|ui| {
                    ui.label("FFT Size");
                    egui::ComboBox::from_id_salt("fft_size_combo")
                        .selected_text(format!("{}", display.fft_size))
                        .show_ui(ui, |ui| {
                            for &sz in &SpectrumEngine::SIZES {
                                ui.selectable_value(&mut display.fft_size, sz, format!("{sz}"));
                            }
                        });
                });

                ui.horizontal(|ui| {
                    ui.label("Window");
                    egui::ComboBox::from_id_salt("fft_win_combo")
                        .selected_text(display.fft_window.label())
                        .show_ui(ui, |ui| {
                            for w in FftWindow::ALL {
                                ui.selectable_value(&mut display.fft_window, w, w.label());
                            }
                        });
                });

                ui.horizontal(|ui| {
                    ui.label("FFT Max");
                    ui.add(egui::Slider::new(&mut display.fft_max_db, -70.0..=20.0).suffix(" dB"));
                });
                ui.horizontal(|ui| {
                    ui.label("FFT Min");
                    ui.add(
                        egui::Slider::new(&mut display.fft_min_db, -145.0..=-25.0).suffix(" dB"),
                    );
                });
                if display.fft_min_db >= display.fft_max_db - 5.0 {
                    display.fft_min_db = display.fft_max_db - 5.0;
                }

                ui.horizontal(|ui| {
                    ui.label("Smoothing");
                    ui.add(egui::Slider::new(&mut display.fft_smoothing, 0.0..=0.92));
                });

                ui.horizontal(|ui| {
                    if ui.button("Auto Range").clicked() {
                        actions.auto_range_fft = true;
                    }
                    ui.checkbox(&mut display.dc_spike_removal, "DC Removal");
                });

                ui.horizontal(|ui| {
                    ui.checkbox(&mut display.peak_hold, "Peak Hold");
                    if display.peak_hold && ui.small_button("Reset").clicked() {
                        actions.clear_fft_peaks = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Color Map");
                    egui::ComboBox::from_id_salt("wf_colormap_combo")
                        .selected_text(display.colormap.label())
                        .show_ui(ui, |ui| {
                            for cm in ColorMap::ALL {
                                ui.selectable_value(&mut display.colormap, cm, cm.label());
                            }
                        });
                });
            });

            // ================================================================
            // 5. FREQUENCY MANAGER (Fixed slot #5)
            // ================================================================
            sdrpp_module_section(
                ui,
                "mod_freq_mgr",
                "Frequency Manager",
                &mut collapse.freq_mgr_open,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Area:").small().color(theme::TEXT_MUTED));
                        let loc_text = if freq_mgr.locating_in_progress {
                            "Detecting location..."
                        } else if freq_mgr.detected_location.is_empty() {
                            "Default"
                        } else {
                            freq_mgr.detected_location.as_str()
                        };
                        ui.label(
                            RichText::new(loc_text)
                                .small()
                                .strong()
                                .color(theme::ACCENT_CYAN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icons::refresh_button(
                                ui,
                                egui::vec2(22.0, 18.0),
                                !freq_mgr.locating_in_progress,
                            )
                            .on_hover_text(
                                "Detect approximate location and populate local frequencies",
                            )
                            .clicked()
                            {
                                actions.refresh_geo_frequencies = true;
                            }
                        });
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Sources:").small().color(theme::TEXT_MUTED));
                        ui.label(
                            RichText::new(&freq_mgr.verified_sources_summary)
                                .small()
                                .color(theme::PLAY_GREEN),
                        );
                    });

                    ui.horizontal(|ui| {
                        ui.label("List");
                        egui::ComboBox::from_id_salt("fm_list_combo")
                            .width(ui.available_width() - 8.0)
                            .selected_text(&freq_mgr.selected_list)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut freq_mgr.selected_list,
                                    "All".to_string(),
                                    "All Lists",
                                );
                                for l in &freq_mgr.lists {
                                    ui.selectable_value(&mut freq_mgr.selected_list, l.clone(), l);
                                }
                            });
                    });

                    ui.horizontal(|ui| {
                        if ui.button("Add").on_hover_text("Bookmark current VFO").clicked() {
                            freq_mgr.editor_open = true;
                            freq_mgr.editing_index = None;
                            freq_mgr.draft_name =
                                format!("{:.3} MHz", vfo_freq_hz as f64 / 1_000_000.0);
                            freq_mgr.draft_freq_hz = vfo_freq_hz;
                            freq_mgr.draft_bw_hz = demod_cfg.bandwidth_hz;
                            freq_mgr.draft_mode = demod_cfg.mode;
                        }
                        let has_sel = freq_mgr
                            .selected_index
                            .map(|i| i < freq_mgr.bookmarks.len())
                            .unwrap_or(false);
                        if ui.add_enabled(has_sel, egui::Button::new("Edit")).clicked() {
                            if let Some(idx) = freq_mgr.selected_index {
                                let bm = &freq_mgr.bookmarks[idx];
                                freq_mgr.editor_open = true;
                                freq_mgr.editing_index = Some(idx);
                                freq_mgr.draft_name = bm.name.clone();
                                freq_mgr.draft_freq_hz = bm.frequency_hz;
                                freq_mgr.draft_bw_hz = bm.bandwidth_hz;
                                freq_mgr.draft_mode = bm.mode;
                            }
                        }
                        if ui.add_enabled(has_sel, egui::Button::new("Delete")).clicked() {
                            if let Some(idx) = freq_mgr.selected_index {
                                if idx < freq_mgr.bookmarks.len() {
                                    freq_mgr.bookmarks.remove(idx);
                                    freq_mgr.selected_index = None;
                                }
                            }
                        }
                        if ui.add_enabled(has_sel, egui::Button::new("Apply")).clicked() {
                            if let Some(idx) = freq_mgr.selected_index {
                                if let Some(bm) = freq_mgr.bookmarks.get(idx) {
                                    actions.apply_bookmark = Some(bm.clone());
                                }
                            }
                        }
                    });

                    if freq_mgr.editor_open {
                        egui::Frame::new()
                            .fill(theme::BG_PANEL)
                            .stroke(Stroke::new(1.0, theme::ACCENT_BLUE))
                            .inner_margin(6.0)
                            .corner_radius(CornerRadius::same(2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Name");
                                    ui.text_edit_singleline(&mut freq_mgr.draft_name);
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Freq (Hz)");
                                    ui.add(
                                        egui::DragValue::new(&mut freq_mgr.draft_freq_hz)
                                            .speed(1000.0)
                                            .range(10_000..=6_000_000_000u64),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Mode");
                                    egui::ComboBox::from_id_salt("bm_edit_mode")
                                        .selected_text(freq_mgr.draft_mode.label())
                                        .show_ui(ui, |ui| {
                                            for m in DemodMode::ALL {
                                                ui.selectable_value(
                                                    &mut freq_mgr.draft_mode,
                                                    m,
                                                    m.label(),
                                                );
                                            }
                                        });
                                });
                                ui.horizontal(|ui| {
                                    if ui.button("Save").clicked() {
                                        let list = if freq_mgr.selected_list == "All" {
                                            "General".to_string()
                                        } else {
                                            freq_mgr.selected_list.clone()
                                        };
                                        let entry = FrequencyBookmark {
                                            name: if freq_mgr.draft_name.trim().is_empty() {
                                                "Station".into()
                                            } else {
                                                freq_mgr.draft_name.trim().to_string()
                                            },
                                            list_name: list,
                                            frequency_hz: freq_mgr.draft_freq_hz,
                                            bandwidth_hz: freq_mgr.draft_bw_hz,
                                            mode: freq_mgr.draft_mode,
                                            user_custom: true,
                                            source: "User".into(),
                                        };
                                        if let Some(idx) = freq_mgr.editing_index {
                                            if idx < freq_mgr.bookmarks.len() {
                                                freq_mgr.bookmarks[idx] = entry;
                                            }
                                        } else {
                                            freq_mgr.bookmarks.push(entry);
                                        }
                                        freq_mgr.editor_open = false;
                                    }
                                    if ui.button("Cancel").clicked() {
                                        freq_mgr.editor_open = false;
                                    }
                                });
                            });
                    }

                    let visible_count = freq_mgr
                        .bookmarks
                        .iter()
                        .filter(|bm| {
                            freq_mgr.selected_list == "All"
                                || bm.list_name == freq_mgr.selected_list
                        })
                        .count();

                    ui.horizontal(|ui| {
                        ui.checkbox(&mut freq_mgr.show_bookmarks_in_spectrum, "Bookmarks");
                        ui.checkbox(&mut freq_mgr.show_band_plan, "Band Plan");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{visible_count} ch"))
                                    .small()
                                    .color(theme::TEXT_MUTED),
                            );
                        });
                    });

                    egui::Frame::new()
                        .fill(Color32::from_rgb(13, 15, 18))
                        .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(2))
                        .inner_margin(egui::Margin::symmetric(3, 3))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::ScrollArea::vertical()
                                .id_salt("fm_bookmarks_scroll")
                                .auto_shrink([false, false])
                                .min_scrolled_height(564.0)
                                .max_height(564.0)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 1.5;
                                    let font =
                                        egui::FontId::new(11.0, egui::FontFamily::Monospace);
                                    let char_w = ui
                                        .painter()
                                        .layout_no_wrap("M".to_string(), font.clone(), Color32::WHITE)
                                        .size()
                                        .x
                                        .max(5.5);

                                    for (idx, bm) in freq_mgr.bookmarks.iter().enumerate() {
                                        if freq_mgr.selected_list != "All"
                                            && bm.list_name != freq_mgr.selected_list
                                        {
                                            continue;
                                        }
                                        let is_sel = freq_mgr.selected_index == Some(idx);
                                        let row_w = ui.available_width();
                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(row_w, 19.0),
                                            egui::Sense::click(),
                                        );

                                        if is_sel {
                                            ui.painter().rect(
                                                rect,
                                                CornerRadius::same(2),
                                                theme::ACCENT_BLUE,
                                                Stroke::new(1.0, Color32::WHITE),
                                                StrokeKind::Inside,
                                            );
                                        } else if resp.hovered() {
                                            ui.painter().rect_filled(
                                                rect,
                                                CornerRadius::same(2),
                                                theme::BG_WIDGET_HOVER,
                                            );
                                        }

                                        let name_col = if is_sel || resp.hovered() {
                                            Color32::WHITE
                                        } else {
                                            theme::TEXT_PRIMARY
                                        };
                                        let meta_col = if is_sel {
                                            Color32::WHITE
                                        } else if resp.hovered() {
                                            theme::ACCENT_CYAN
                                        } else {
                                            theme::TEXT_MUTED
                                        };

                                        let right_txt = format!(
                                            "{:>8.3}M {:<3}",
                                            bm.frequency_hz as f64 / 1_000_000.0,
                                            bm.mode.label()
                                        );
                                        let right_galley = ui.painter().layout_no_wrap(
                                            right_txt,
                                            font.clone(),
                                            meta_col,
                                        );
                                        let right_x =
                                            rect.right() - 5.0 - right_galley.size().x;
                                        let left_x = rect.left() + 5.0;
                                        let avail_name_w =
                                            (right_x - left_x - 8.0).max(char_w * 5.0);
                                        let max_chars =
                                            ((avail_name_w / char_w).floor() as usize).max(5);
                                        let left_txt = truncate_str(&bm.name, max_chars);

                                        ui.painter().text(
                                            egui::pos2(left_x, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            left_txt,
                                            font.clone(),
                                            name_col,
                                        );
                                        ui.painter().galley(
                                            egui::pos2(
                                                right_x,
                                                rect.center().y - right_galley.size().y * 0.5,
                                            ),
                                            right_galley,
                                            meta_col,
                                        );

                                        let src_note = if bm.source.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" [{}]", bm.source)
                                        };
                                        let resp = resp.on_hover_text(format!(
                                            "{} ({:.6} MHz, {}){}",
                                            bm.name,
                                            bm.frequency_hz as f64 / 1_000_000.0,
                                            bm.mode.label(),
                                            src_note
                                        ));
                                        if resp.clicked() {
                                            freq_mgr.selected_index = Some(idx);
                                            if is_mobile {
                                                actions.apply_bookmark = Some(bm.clone());
                                                if is_portrait {
                                                    actions.close_mobile_drawer = true;
                                                }
                                            }
                                        }
                                        if resp.double_clicked() {
                                            actions.apply_bookmark = Some(bm.clone());
                                        }
                                    }
                                });
                        });
                },
            );

            // ================================================================
            // 6. RECORDER (Fixed slot #6)
            // ================================================================
            sdrpp_module_section(
                ui,
                "mod_recorder",
                "Recorder",
                &mut collapse.recorder_open,
                |ui| {
                    ui.add_enabled_ui(!recorder.is_recording, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Mode");
                            egui::ComboBox::from_id_salt("rec_mode_combo")
                                .selected_text(recorder.mode.label())
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut recorder.mode,
                                        RecordMode::Audio,
                                        RecordMode::Audio.label(),
                                    );
                                    ui.selectable_value(
                                        &mut recorder.mode,
                                        RecordMode::Baseband,
                                        RecordMode::Baseband.label(),
                                    );
                                });
                        });

                        ui.horizontal(|ui| {
                            ui.label("Format");
                            egui::ComboBox::from_id_salt("rec_fmt_combo")
                                .selected_text(recorder.sample_format.label())
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut recorder.sample_format,
                                        WavSampleFormat::Int16,
                                        WavSampleFormat::Int16.label(),
                                    );
                                    ui.selectable_value(
                                        &mut recorder.sample_format,
                                        WavSampleFormat::Float32,
                                        WavSampleFormat::Float32.label(),
                                    );
                                });
                        });

                        ui.horizontal(|ui| {
                            ui.label("Prefix");
                            ui.text_edit_singleline(&mut recorder.name_prefix);
                        });
                    });

                    if recorder.mode == RecordMode::Audio {
                        ui.checkbox(&mut recorder.ignore_silence, "Ignore Silence (Squelch)");
                    }

                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        if !recorder.is_recording {
                            if icons::icon_text_button(
                                ui,
                                IconGlyph::RecordCircle,
                                "Record",
                                false,
                                true,
                            )
                            .clicked()
                            {
                                actions.start_recording = true;
                            }
                        } else if icons::icon_text_button_colored(
                            ui,
                            IconGlyph::StopSquare,
                            Some(theme::STOP_RED),
                            "Stop & Download WAV",
                            false,
                            true,
                        )
                        .clicked()
                        {
                            actions.stop_recording = true;
                        }

                        let secs = recorder.duration_secs();
                        let hh = (secs as u64) / 3600;
                        let mm = ((secs as u64) % 3600) / 60;
                        let ss = secs % 60.0;
                        let mb = recorder.recorded_bytes() as f64 / (1024.0 * 1024.0);
                        ui.label(
                            RichText::new(format!("{hh:02}:{mm:02}:{ss:04.1}  ({mb:.1} MB)"))
                                .monospace()
                                .size(11.5),
                        );
                    });

                    draw_stereo_vu_bar(ui, "I/L", recorder.peak_left);
                    draw_stereo_vu_bar(ui, "Q/R", recorder.peak_right);

                    if let Some((ref fname, bytes)) = recorder.last_saved_file {
                        ui.label(
                            RichText::new(format!(
                                "Saved: {} ({:.2} MB)",
                                fname,
                                bytes as f64 / (1024.0 * 1024.0)
                            ))
                            .small()
                            .color(theme::PLAY_GREEN),
                        );
                    }
                },
            );

            // ================================================================
            // 7. HF DIGITAL (WSJT-X 13 Modes, PSK31–250/QPSK, FreeDV RADE v1/v2, VARA HF/FM)
            // ================================================================
            sdrpp_module_section(
                ui,
                "mod_hf_digital",
                "HF Digital",
                &mut collapse.hf_digital_open,
                |ui| {
                    let hf_act = render_hf_digital_sidebar_section(ui, hf_digi);
                    actions.hf_digi.merge(hf_act);
                },
            );

            // ================================================================
            // 8. SSTV (Auto-Detect VIS + Free-Run Sync Image Decoder & PNG Export)
            // ================================================================
            sdrpp_module_section(
                ui,
                "mod_sstv",
                "SSTV",
                &mut collapse.sstv_open,
                |ui| {
                    let sstv_act = render_sstv_sidebar_section(ui, sstv, sstv_ui);
                    actions.sstv.merge(sstv_act);
                },
            );

            // ================================================================
            // 9. ISM DECODE (Pure-Rust rtl_433 OOK/FSK Sub-GHz Decoder)
            // ================================================================
            sdrpp_module_section(
                ui,
                "mod_ism_decode",
                "ISM decode",
                &mut collapse.ism_decode_open,
                |ui| {
                    let ism_act =
                        show_ism_sidebar_section(ui, ism, hardware.is_running(), vfo_freq_hz);
                    actions.ism.merge(ism_act);
                },
            );

            // ================================================================
            // 10. DEBUG LOG (Structured WebUSB / Network / DSP Diagnostic Console)
            // ================================================================
            let (_, _, err_cnt) = debug_log::counts();
            let dbg_title = if err_cnt > 0 {
                format!("Debug Log ({err_cnt} err)")
            } else {
                "Debug Log".to_string()
            };
            sdrpp_module_section(
                ui,
                "mod_debug_log",
                &dbg_title,
                &mut collapse.debug_log_open,
                |ui| {
                    let (transport_lbl, bps) = {
                        let hw = hardware.shared.borrow();
                        (hw.active_transport_label.clone(), hw.bytes_per_sec)
                    };
                    let dbg_act = show_debug_log_sidebar_section(
                        ui,
                        debug_log_cfg,
                        &transport_lbl,
                        bps,
                    );
                    actions.debug_log.merge(dbg_act);
                },
            );
        });

    actions
}

fn show_webusb_controls(
    ui: &mut Ui,
    cfg: &mut SourceSettings,
    hardware: &HardwareController,
    is_running: bool,
    actions: &mut SidebarActions,
) {
    let supported = js_bridge::js_webusb_supported();
    if !supported {
        let warn_msg = if js_bridge::js_is_android_webview() {
            "Android in-app WebView disables WebUSB - tap 'Open in Chrome' below (with USB-C OTG) or select WebSocket IQ."
        } else {
            "WebUSB unavailable here - use Android Chrome + USB-C OTG, desktop Chromium, or select WebSocket IQ."
        };
        ui.label(
            RichText::new(warn_msg)
                .small()
                .color(theme::WARN_AMBER),
        );
        if js_bridge::js_is_android() {
            let chrome_btn = egui::Button::new(
                RichText::new("Open in Google Chrome")
                    .small()
                    .strong()
                    .color(egui::Color32::BLACK),
            )
            .fill(theme::WARN_AMBER);
            if ui.add(chrome_btn).clicked() {
                js_bridge::js_open_in_android_chrome();
            }
        }
    }

    let has_paired_for_kind = {
        let st = hardware.shared.borrow();
        st.paired_usb_devices
            .iter()
            .any(|d| cfg.kind.matches_usb_device(d))
    };
    let can_disconnect = (supported && has_paired_for_kind) || is_running;

    ui.horizontal(|ui| {
        if ui
            .add_enabled(!is_running && supported, egui::Button::new("Pair USB SDR"))
            .on_hover_text("Pair a WebUSB SDR for the selected source")
            .clicked()
        {
            hardware.pair_usb_device(cfg.kind);
        }
        if ui
            .add_enabled(!is_running && supported, egui::Button::new("Auto"))
            .on_hover_text("Auto-detect any connected USB SDR and apply its hardware presets")
            .clicked()
        {
            hardware.auto_detect_usb_device();
        }
        let refresh_resp =
            icons::refresh_button(ui, egui::vec2(24.0, 20.0), !is_running && supported)
                .on_hover_text("Refresh paired WebUSB devices");
        if refresh_resp.clicked() {
            hardware.refresh_paired_usb();
        }

        let btn_size = egui::vec2(
            refresh_resp.rect.width().max(24.0),
            refresh_resp.rect.height().max(20.0),
        );
        if icons::cross_button(ui, btn_size, can_disconnect)
            .on_hover_text("Disconnect WebUSB device")
            .clicked()
        {
            hardware.disconnect_usb_device(cfg.kind);
        }
    });

    {
        let mut switched_usb_dev = None;
        {
            let mut st = hardware.shared.borrow_mut();
            let matching: Vec<_> = st
                .paired_usb_devices
                .iter()
                .filter(|d| cfg.kind.matches_usb_device(d))
                .cloned()
                .collect();
            if !matching.is_empty() {
                let current_label = st
                    .selected_usb_id
                    .and_then(|id| matching.iter().find(|d| d.id == id))
                    .map(|d| d.display_label())
                    .unwrap_or_else(|| matching[0].display_label());
                ui.add_enabled_ui(!is_running, |ui| {
                    egui::ComboBox::from_id_salt("paired_usb_select")
                        .width(ui.available_width())
                        .selected_text(current_label)
                        .show_ui(ui, |ui| {
                            for d in &matching {
                                if ui
                                    .selectable_value(
                                        &mut st.selected_usb_id,
                                        Some(d.id),
                                        d.display_label(),
                                    )
                                    .changed()
                                {
                                    switched_usb_dev = Some(d.clone());
                                }
                            }
                        });
                });
            }
        }
        if let Some(d) = switched_usb_dev {
            let det = {
                let st = hardware.shared.borrow();
                st.detected_devices
                    .iter()
                    .find(|det| det.usb_id == Some(d.id))
                    .cloned()
            }
            .or_else(|| autodetect::detect_usb_basic(&d));
            if let Some(det) = det {
                autodetect::apply_detected_preset(cfg, &det);
                hardware.shared.borrow_mut().record_detected_device(det);
            }
        }
    }

    let active_detected: Option<DetectedSdrDevice> = {
        let st = hardware.shared.borrow();
        let selected_dev = st
            .selected_usb_id
            .and_then(|id| {
                st.paired_usb_devices
                    .iter()
                    .find(|d| d.id == id && cfg.kind.matches_usb_device(d))
            })
            .or_else(|| {
                st.paired_usb_devices
                    .iter()
                    .find(|d| cfg.kind.matches_usb_device(d))
            });
        if let Some(dev) = selected_dev {
            st.detected_devices
                .iter()
                .find(|det| det.usb_id == Some(dev.id))
                .cloned()
                .or_else(|| autodetect::detect_usb_basic(dev))
        } else if is_running {
            st.detected_for_kind(cfg.kind).cloned()
        } else {
            None
        }
    };

    if let Some(ref det) = active_detected {
        show_detected_sdr_card(ui, det);
        ui.add_space(3.0);
    } else if supported {
        ui.label(
            RichText::new(
                "Click 'Pair USB SDR' or 'Auto' to auto-detect connected receiver & presets.",
            )
            .small()
            .color(theme::TEXT_MUTED),
        );
    }

    // Sample Rate Dropdown (uses probed hardware rates when reported by the connected board)
    let static_rates: &[(u32, &str)] = match cfg.kind {
        SourceKind::RtlSdrUsb => rtlsdr::SAMPLE_RATES,
        SourceKind::Rx888Usb => rx888::SAMPLE_RATES,
        SourceKind::SdrplayUsb => sdrplay::SAMPLE_RATES,
        SourceKind::AirspyUsb => airspy::SAMPLE_RATES,
        SourceKind::AirspyHfUsb => airspyhf::SAMPLE_RATES,
        SourceKind::HackRfUsb => hackrf::SAMPLE_RATES,
        SourceKind::PlutoSdrUsb => plutosdr::SAMPLE_RATES,
        SourceKind::BladeRfUsb => bladerf::SAMPLE_RATES,
        SourceKind::LimeSdrUsb => limesdr::SAMPLE_RATES,
        _ => rtlsdr::SAMPLE_RATES,
    };
    let dynamic_rates: Vec<(u32, String)> = active_detected
        .as_ref()
        .filter(|det| !det.supported_rates_hz.is_empty())
        .map(|det| {
            det.supported_rates_hz
                .iter()
                .map(|&sr| {
                    let lbl = static_rates
                        .iter()
                        .find(|(s, _)| *s == sr)
                        .map(|(_, l)| (*l).to_string())
                        .unwrap_or_else(|| DetectedSdrDevice::format_rate_label(sr));
                    (sr, lbl)
                })
                .collect()
        })
        .unwrap_or_else(|| {
            static_rates
                .iter()
                .map(|&(sr, l)| (sr, l.to_string()))
                .collect()
        });
    ui.add_enabled_ui(!is_running, |ui| {
        ui.horizontal(|ui| {
            ui.label("Sample Rate");
            let cur_lbl = dynamic_rates
                .iter()
                .find(|(sr, _)| *sr == cfg.sample_rate_hz)
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| DetectedSdrDevice::format_rate_label(cfg.sample_rate_hz));
            egui::ComboBox::from_id_salt("usb_sr_combo")
                .selected_text(cur_lbl)
                .show_ui(ui, |ui| {
                    for (sr, lbl) in &dynamic_rates {
                        ui.selectable_value(&mut cfg.sample_rate_hz, *sr, lbl);
                    }
                });
        });
    });

    match cfg.kind {
        SourceKind::RtlSdrUsb => {
            show_rtl_gain_controls(ui, cfg, actions);
        }
        SourceKind::HackRfUsb => {
            ui.horizontal(|ui| {
                ui.label("LNA (IF)");
                let mut lna = cfg.hackrf_lna_db as u32;
                if ui
                    .add(egui::Slider::new(&mut lna, 0..=40).step_by(8.0).suffix(" dB"))
                    .changed()
                {
                    cfg.hackrf_lna_db = lna as u8;
                    actions.source_gain_changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("VGA (BB)");
                let mut vga = cfg.hackrf_vga_db as u32;
                if ui
                    .add(egui::Slider::new(&mut vga, 0..=62).step_by(2.0).suffix(" dB"))
                    .changed()
                {
                    cfg.hackrf_vga_db = vga as u8;
                    actions.source_gain_changed = true;
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut cfg.hackrf_amp_enable, "RF Amp (+14 dB)")
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
                if ui.checkbox(&mut cfg.bias_tee, "Bias-T").changed() {
                    actions.source_gain_changed = true;
                }
            });
        }
        SourceKind::AirspyUsb => {
            ui.horizontal(|ui| {
                if ui.checkbox(&mut cfg.airspy_lna_agc, "LNA AGC").changed() {
                    actions.source_gain_changed = true;
                }
                if ui.checkbox(&mut cfg.airspy_mixer_agc, "Mixer AGC").changed() {
                    actions.source_gain_changed = true;
                }
                if ui.checkbox(&mut cfg.bias_tee, "Bias-T").changed() {
                    actions.source_gain_changed = true;
                }
            });
            ui.add_enabled_ui(!cfg.airspy_lna_agc, |ui| {
                ui.horizontal(|ui| {
                    ui.label("LNA Gain");
                    if ui
                        .add(egui::Slider::new(&mut cfg.airspy_lna_gain, 0..=14))
                        .changed()
                    {
                        actions.source_gain_changed = true;
                    }
                });
            });
            ui.add_enabled_ui(!cfg.airspy_mixer_agc, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Mixer Gain");
                    if ui
                        .add(egui::Slider::new(&mut cfg.airspy_mixer_gain, 0..=15))
                        .changed()
                    {
                        actions.source_gain_changed = true;
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label("IF / VGA");
                if ui
                    .add(egui::Slider::new(&mut cfg.airspy_vga_gain, 0..=15))
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
            });
        }
        SourceKind::PlutoSdrUsb => {
            show_pluto_gain_controls(ui, cfg, actions);
        }
        SourceKind::Rx888Usb => {
            ui.horizontal(|ui| {
                ui.label("HF Atten");
                if ui
                    .add(
                        egui::Slider::new(&mut cfg.rx888_hf_att_db, 0.0..=31.5)
                            .step_by(0.5)
                            .suffix(" dB"),
                    )
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("IF / VGA");
                if ui
                    .add(egui::Slider::new(&mut cfg.rx888_if_gain_idx, 0..=63))
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("VHF LNA");
                if ui
                    .add(egui::Slider::new(&mut cfg.rx888_vhf_lna_idx, 0..=28))
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut cfg.rx888_randomizer, "RAND").changed() {
                    actions.source_gain_changed = true;
                }
                if ui.checkbox(&mut cfg.rx888_dither, "Dither").changed() {
                    actions.source_gain_changed = true;
                }
                if ui.checkbox(&mut cfg.rx888_pga, "PGA").changed() {
                    actions.source_gain_changed = true;
                }
                if ui.checkbox(&mut cfg.bias_tee, "Bias-T").changed() {
                    actions.source_gain_changed = true;
                }
            });
            ui.label(
                RichText::new("Cold-boot FX3 (04b4:00f3) auto-loads SDDC_FX3.img RAM firmware.")
                    .small()
                    .color(theme::TEXT_MUTED),
            );
        }
        SourceKind::SdrplayUsb => {
            let detected_rsp = active_detected
                .as_ref()
                .and_then(|d| d.sdrplay_info.clone())
                .or_else(|| hardware.shared.borrow().detected_sdrplay.clone());

            if let Some(ref info) = detected_rsp {
                cfg.sanitize_for_sdrplay_model(info.model);
            }

            let active_model = detected_rsp.as_ref().map(|d| d.model);
            let ants: &[(u8, &str)] = active_model
                .map(|m| m.antennas())
                .unwrap_or(&[(0, "Antenna A"), (1, "Antenna B"), (2, "Hi-Z (<30 MHz)")]);

            ui.horizontal(|ui| {
                ui.label("Antenna");
                if ants.len() <= 1 {
                    let only_lbl = ants.first().map(|(_, l)| *l).unwrap_or("SMA (50 ohm)");
                    ui.label(RichText::new(only_lbl).color(theme::TEXT_PRIMARY));
                } else {
                    let ant_lbl = ants
                        .iter()
                        .find(|(code, _)| *code == cfg.sdrplay_antenna_port)
                        .map(|(_, l)| *l)
                        .unwrap_or(ants[0].1);
                    egui::ComboBox::from_id_salt("sdrplay_ant_combo")
                        .selected_text(ant_lbl)
                        .show_ui(ui, |ui| {
                            for &(code, lbl) in ants {
                                if ui
                                    .selectable_value(&mut cfg.sdrplay_antenna_port, code, lbl)
                                    .changed()
                                {
                                    actions.source_gain_changed = true;
                                }
                            }
                        });
                }
            });
            ui.horizontal(|ui| {
                ui.label("RF / IF Gain");
                if ui
                    .add(egui::Slider::new(&mut cfg.sdrplay_gain_db, 0..=102).suffix(" dB"))
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
            });
            let lna_lbl = active_model.map(|m| m.lna_label()).unwrap_or("LNA");
            let show_notch = active_model.map(|m| m.has_notch()).unwrap_or(true);
            let notch_lbl = active_model
                .map(|m| m.notch_label())
                .filter(|s| !s.is_empty())
                .unwrap_or("FM/DAB Notch");
            let show_bias = active_model.map(|m| m.has_bias_tee()).unwrap_or(true);

            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut cfg.sdrplay_lna_enable, lna_lbl).changed() {
                    actions.source_gain_changed = true;
                }
                if show_notch
                    && ui
                        .checkbox(&mut cfg.sdrplay_fm_dab_notch, notch_lbl)
                        .changed()
                {
                    actions.source_gain_changed = true;
                }
                if show_bias && ui.checkbox(&mut cfg.bias_tee, "Bias-T").changed() {
                    actions.source_gain_changed = true;
                }
            });
            ui.add_enabled_ui(!is_running, |ui| {
                ui.checkbox(&mut cfg.sdrplay_prefer_isoc, "Prefer Isochronous USB (Alt 1)");
            });
        }
        SourceKind::AirspyHfUsb => {
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut cfg.airspyhf_agc, "HF AGC").changed() {
                    actions.source_gain_changed = true;
                }
                if ui
                    .add_enabled(
                        cfg.airspyhf_agc,
                        egui::Checkbox::new(&mut cfg.airspyhf_agc_high, "High Thresh"),
                    )
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
                if ui
                    .checkbox(&mut cfg.airspyhf_preamp, "Preamp (+6 dB)")
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
                if ui.checkbox(&mut cfg.bias_tee, "Bias-T").changed() {
                    actions.source_gain_changed = true;
                }
            });
            ui.add_enabled_ui(!cfg.airspyhf_agc, |ui| {
                ui.horizontal(|ui| {
                    ui.label("HF Atten");
                    let mut att = cfg.airspyhf_att_db as u32;
                    if ui
                        .add(egui::Slider::new(&mut att, 0..=48).step_by(6.0).suffix(" dB"))
                        .changed()
                    {
                        cfg.airspyhf_att_db = att as u8;
                        actions.source_gain_changed = true;
                    }
                });
            });
        }
        SourceKind::BladeRfUsb => {
            ui.horizontal(|ui| {
                if ui.checkbox(&mut cfg.bladerf_agc, "Hardware AGC").changed() {
                    actions.source_gain_changed = true;
                }
                if ui.checkbox(&mut cfg.bias_tee, "Bias-T").changed() {
                    actions.source_gain_changed = true;
                }
            });
            ui.add_enabled_ui(!cfg.bladerf_agc, |ui| {
                ui.horizontal(|ui| {
                    ui.label("RX Gain");
                    if ui
                        .add(egui::Slider::new(&mut cfg.bladerf_gain_db, -15..=60).suffix(" dB"))
                        .changed()
                    {
                        actions.source_gain_changed = true;
                    }
                });
            });
        }
        SourceKind::LimeSdrUsb => {
            ui.horizontal(|ui| {
                ui.label("LNA Path");
                let path_lbl = match cfg.limesdr_lna_path {
                    1 => "LNAH (>1.5 GHz)",
                    2 => "LNAL (<1.5 GHz)",
                    3 => "LNAW (Wideband)",
                    _ => "Auto",
                };
                egui::ComboBox::from_id_salt("limesdr_path_combo")
                    .selected_text(path_lbl)
                    .show_ui(ui, |ui| {
                        for (code, lbl) in [
                            (0u8, "Auto"),
                            (1u8, "LNAH (>1.5 GHz)"),
                            (2u8, "LNAL (<1.5 GHz)"),
                            (3u8, "LNAW (Wideband)"),
                        ] {
                            if ui
                                .selectable_value(&mut cfg.limesdr_lna_path, code, lbl)
                                .changed()
                            {
                                actions.source_gain_changed = true;
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("TIA/PGA Gain");
                if ui
                    .add(egui::Slider::new(&mut cfg.limesdr_gain_db, 0..=73).suffix(" dB"))
                    .changed()
                {
                    actions.source_gain_changed = true;
                }
            });
            ui.add_enabled_ui(!is_running, |ui| {
                ui.checkbox(
                    &mut cfg.limesdr_12bit_compressed,
                    "12-bit Packed MIMO Frames",
                );
            });
        }
        _ => {}
    }
}

fn show_detected_sdr_card(ui: &mut Ui, det: &DetectedSdrDevice) {
    egui::Frame::new()
        .fill(Color32::from_rgb(15, 22, 27))
        .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Detected:")
                        .small()
                        .color(theme::TEXT_MUTED),
                );
                ui.label(
                    RichText::new(&det.model_name)
                        .small()
                        .strong()
                        .color(theme::PLAY_GREEN),
                );
                if !det.serial.is_empty() {
                    ui.label(
                        RichText::new(format!("[{}]", det.serial))
                            .small()
                            .monospace()
                            .color(theme::ACCENT_CYAN),
                    );
                }
            });
            let detail = if det.vid != 0 || det.pid != 0 {
                format!("{:04x}:{:04x} - {}", det.vid, det.pid, det.state_badge)
            } else {
                det.state_badge.clone()
            };
            ui.label(RichText::new(detail).small().color(theme::TEXT_MUTED));
        });
}

fn show_funcube_audio_controls(
    ui: &mut Ui,
    cfg: &mut SourceSettings,
    hardware: &HardwareController,
    is_running: bool,
    actions: &mut SidebarActions,
) {
    let hid_supported = js_bridge::js_webhid_supported();
    let (hid_label, inputs, detected_fcd) = {
        let st = hardware.shared.borrow();
        (
            st.funcube_hid_label.clone(),
            st.audio_iq_inputs.clone(),
            st.detected_for_kind(SourceKind::FuncubeAudioUsb).cloned(),
        )
    };

    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !is_running && hid_supported,
                egui::Button::new("Pair FUNcube HID"),
            )
            .on_hover_text("Optional: authorize WebHID VFO & gain control for FUNcube Pro / Pro+")
            .clicked()
        {
            hardware.pair_funcube_hid();
        }
        if icons::refresh_button(ui, egui::vec2(24.0, 20.0), !is_running)
            .on_hover_text("Refresh USB stereo audio IQ input devices & FUNcube HID")
            .clicked()
        {
            hardware.refresh_paired_hid();
            hardware.refresh_audio_iq_inputs();
        }
    });

    if let Some(ref det) = detected_fcd {
        show_detected_sdr_card(ui, det);
        ui.add_space(3.0);
    } else if let Some(lbl) = hid_label {
        ui.label(
            RichText::new(format!("● WebHID: {lbl}"))
                .small()
                .color(theme::PLAY_GREEN),
        );
    } else {
        ui.label(
            RichText::new("SoftRock / QDX / QMX stream directly via Stereo Audio Input.")
                .small()
                .color(theme::TEXT_MUTED),
        );
    }

    ui.add_enabled_ui(!is_running, |ui| {
        ui.horizontal(|ui| {
            ui.label("Audio In");
            let selected_lbl = if cfg.funcube_device_id.is_empty() {
                "Default Stereo Input".to_string()
            } else {
                inputs
                    .iter()
                    .find(|d| d.id == cfg.funcube_device_id)
                    .map(|d| truncate_str(&d.label, 24))
                    .unwrap_or_else(|| "Selected USB Audio".to_string())
            };
            egui::ComboBox::from_id_salt("fcd_audio_in_combo")
                .width((ui.available_width() - 4.0).max(90.0))
                .selected_text(selected_lbl)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut cfg.funcube_device_id,
                        String::new(),
                        "Default Stereo Input",
                    );
                    for inp in &inputs {
                        if !inp.id.is_empty() {
                            ui.selectable_value(
                                &mut cfg.funcube_device_id,
                                inp.id.clone(),
                                &inp.label,
                            );
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Sample Rate");
            let cur_lbl = funcube::SAMPLE_RATES
                .iter()
                .find(|(sr, _)| *sr == cfg.sample_rate_hz)
                .map(|(_, l)| *l)
                .unwrap_or("192 kS/s");
            egui::ComboBox::from_id_salt("fcd_sr_combo")
                .selected_text(cur_lbl)
                .show_ui(ui, |ui| {
                    for &(sr, lbl) in funcube::SAMPLE_RATES {
                        ui.selectable_value(&mut cfg.sample_rate_hz, sr, lbl);
                    }
                });
        });
    });

    ui.horizontal_wrapped(|ui| {
        if ui.checkbox(&mut cfg.funcube_lna_enable, "LNA").changed() {
            actions.source_gain_changed = true;
        }
        if ui.checkbox(&mut cfg.funcube_mixer_enable, "Mixer").changed() {
            actions.source_gain_changed = true;
        }
        if ui.checkbox(&mut cfg.bias_tee, "Bias-T").changed() {
            actions.source_gain_changed = true;
        }
        if ui.checkbox(&mut cfg.funcube_swap_iq, "Swap I/Q").changed() {
            actions.source_gain_changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("FCD IF Gain");
        if ui
            .add(egui::Slider::new(&mut cfg.funcube_if_gain_db, 0..=59).suffix(" dB"))
            .changed()
        {
            actions.source_gain_changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Digital Gain");
        if ui
            .add(
                egui::Slider::new(&mut cfg.funcube_software_gain_db, -24.0..=36.0)
                    .step_by(0.5)
                    .suffix(" dB"),
            )
            .changed()
        {
            actions.source_gain_changed = true;
        }
    });
}

fn show_lna_permission_bar(
    ui: &mut Ui,
    cfg: &SourceSettings,
    hardware: &HardwareController,
    is_running: bool,
) {
    let target_space = cfg.target_address_space();
    let (perm, lna_requesting) = {
        let st = hardware.shared.borrow();
        (st.perm_for_space(target_space), st.lna_requesting)
    };

    if target_space == AddressSpaceKind::Public {
        ui.label(
            RichText::new("● Target: Public endpoint")
                .small()
                .color(theme::TEXT_MUTED),
        );
        return;
    }

    match perm {
        LocalNetworkPermState::NotRequired => {
            ui.label(
                RichText::new("● Local Network: Direct local origin")
                    .small()
                    .color(theme::PLAY_GREEN),
            );
        }
        LocalNetworkPermState::Granted => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("● Local Network: Allowed")
                        .small()
                        .strong()
                        .color(theme::PLAY_GREEN),
                );
                if icons::refresh_button(
                    ui,
                    egui::vec2(22.0, 18.0),
                    !is_running && !lna_requesting,
                )
                .on_hover_text("Re-check Chrome Local Network Access permission")
                .clicked()
                {
                    hardware.refresh_lna_permissions();
                }
            });
        }
        LocalNetworkPermState::Denied => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("✕ Local Network: Blocked")
                        .small()
                        .strong()
                        .color(theme::STOP_RED),
                );
                if icons::refresh_button(
                    ui,
                    egui::vec2(22.0, 18.0),
                    !is_running && !lna_requesting,
                )
                .on_hover_text("Re-check Chrome Local Network Access permission")
                .clicked()
                {
                    hardware.refresh_lna_permissions();
                }
            });
            ui.label(
                RichText::new(
                    "Open Chrome's address-bar site settings icon and set \"Local network\" to Allow.",
                )
                .small()
                .color(theme::WARN_AMBER),
            );
        }
        LocalNetworkPermState::Prompt | LocalNetworkPermState::Unknown => {
            ui.horizontal(|ui| {
                let btn_txt = if lna_requesting {
                    "Waiting for Chrome..."
                } else {
                    "Allow Local Network"
                };
                if ui
                    .add_enabled(
                        !is_running && !lna_requesting,
                        egui::Button::new(btn_txt),
                    )
                    .on_hover_text(
                        "Ask Chrome for permission to access devices on your local network",
                    )
                    .clicked()
                {
                    hardware.request_local_network_access(cfg, ui.ctx().clone());
                }
                if icons::refresh_button(
                    ui,
                    egui::vec2(22.0, 18.0),
                    !is_running && !lna_requesting,
                )
                .on_hover_text("Refresh Chrome Local Network Access status")
                .clicked()
                {
                    hardware.refresh_lna_permissions();
                }
            });
            let (note, col) = if lna_requesting {
                (
                    "● Confirm \"Allow\" in Chrome's local network popup",
                    theme::WARN_AMBER,
                )
            } else {
                (
                    "◐ Chrome prompts to access local network devices",
                    theme::ACCENT_CYAN,
                )
            };
            ui.label(RichText::new(note).small().color(col));
        }
    }
    ui.add_space(2.0);
}

fn show_network_controls(
    ui: &mut Ui,
    cfg: &mut SourceSettings,
    hardware: &HardwareController,
    is_running: bool,
) {
    show_lna_permission_bar(ui, cfg, hardware, is_running);

    ui.add_enabled_ui(!is_running, |ui| {
        ui.horizontal(|ui| {
            ui.label("WS URL");
            ui.add(
                egui::TextEdit::singleline(&mut cfg.ws_url)
                    .hint_text("ws://192.168.1.50:8080/iq")
                    .desired_width(ui.available_width() - 4.0),
            );
        });

        ui.horizontal(|ui| {
            ui.label("IQ Format");
            egui::ComboBox::from_id_salt("ws_iq_format_combo")
                .width(ui.available_width() - 4.0)
                .selected_text(cfg.ws_format.label())
                .show_ui(ui, |ui| {
                    for fmt in WsIqFormat::ALL {
                        ui.selectable_value(&mut cfg.ws_format, fmt, fmt.label());
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Sample Rate");
            egui::ComboBox::from_id_salt("ws_sr_combo")
                .selected_text(format!("{:.3} MS/s", cfg.sample_rate_hz as f64 / 1e6))
                .show_ui(ui, |ui| {
                    for &(sr, lbl) in WS_SAMPLE_RATES {
                        ui.selectable_value(&mut cfg.sample_rate_hz, sr, lbl);
                    }
                });
        });

        ui.checkbox(&mut cfg.ws_json_control, "JSON Tune Commands")
            .on_hover_text(
                "Send {\"cmd\":\"open\"/\"tune\",\"freq\":...} JSON text frames over the WebSocket",
            );
    });
}

fn show_rtl_gain_controls(
    ui: &mut Ui,
    cfg: &mut SourceSettings,
    actions: &mut SidebarActions,
) {
    ui.horizontal(|ui| {
        if ui.checkbox(&mut cfg.rtl_tuner_agc, "Tuner AGC").changed() {
            actions.source_gain_changed = true;
        }
        if ui.checkbox(&mut cfg.rtl_digital_agc, "RTL AGC").changed() {
            actions.source_gain_changed = true;
        }
        if ui.checkbox(&mut cfg.bias_tee, "Bias-T").changed() {
            actions.source_gain_changed = true;
        }
    });

    ui.add_enabled_ui(!cfg.rtl_tuner_agc, |ui| {
        let mut gain_db = cfg.rtl_gain_tenths_db as f32 * 0.1;
        ui.horizontal(|ui| {
            ui.label("Gain");
            if ui
                .add(egui::Slider::new(&mut gain_db, 0.0..=49.6).suffix(" dB"))
                .changed()
            {
                let req_tenths = (gain_db * 10.0).round() as i32;
                let snapped = rtlsdr::R82XX_GAINS_TENTHS_DB
                    .iter()
                    .copied()
                    .min_by_key(|&g| (g - req_tenths).abs())
                    .unwrap_or(280);
                cfg.rtl_gain_tenths_db = snapped;
                actions.source_gain_changed = true;
            }
        });
    });

    ui.horizontal(|ui| {
        ui.label("Freq Corr");
        if ui
            .add(
                egui::DragValue::new(&mut cfg.ppm_correction)
                    .range(-200..=200)
                    .suffix(" PPM"),
            )
            .changed()
        {
            actions.source_gain_changed = true;
        }
    });
}

fn show_pluto_gain_controls(
    ui: &mut Ui,
    cfg: &mut SourceSettings,
    actions: &mut SidebarActions,
) {
    if ui
        .checkbox(&mut cfg.pluto_agc, "AD9361 Slow-Attack AGC")
        .changed()
    {
        actions.source_gain_changed = true;
    }
    ui.add_enabled_ui(!cfg.pluto_agc, |ui| {
        ui.horizontal(|ui| {
            ui.label("HW Gain");
            if ui
                .add(egui::Slider::new(&mut cfg.pluto_gain_db, -3..=71).suffix(" dB"))
                .changed()
            {
                actions.source_gain_changed = true;
            }
        });
    });
}

fn draw_stereo_vu_bar(ui: &mut Ui, label: &str, level: f32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{label:>3}")).monospace().small().color(theme::TEXT_MUTED));
        let avail = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(avail, 9.0), egui::Sense::hover());
        ui.painter().rect(
            rect,
            CornerRadius::same(1),
            Color32::from_rgb(13, 15, 18),
            Stroke::new(1.0, theme::BORDER_SUBTLE),
            StrokeKind::Inside,
        );

        let db = 20.0 * level.max(1e-4).log10();
        let frac = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        if frac > 0.01 {
            let fill = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 1.0, rect.top() + 1.0),
                egui::vec2((rect.width() - 2.0) * frac, rect.height() - 2.0),
            );
            let col = if frac > 0.90 {
                theme::STOP_RED
            } else if frac > 0.72 {
                theme::WARN_AMBER
            } else {
                theme::PLAY_GREEN
            };
            ui.painter().rect_filled(fill, CornerRadius::ZERO, col);
        }
    });
}

fn render_voice_deinvert_controls(
    ui: &mut Ui,
    deinvert: &mut VoiceDeinvertConfig,
    test_burst: &mut bool,
) {
    deinvert.sanitize();

    ui.checkbox(&mut deinvert.enabled, "Voice De-Inversion (Descrambler)")
        .on_hover_text(
            "Pure-Rust analog voice-inversion & split-band voice descrambler (Selectone ST-20B / PMR / Marine / Land-Mobile)",
        );

    if !deinvert.enabled {
        return;
    }

    ui.add_space(2.0);
    egui::Frame::new()
        .fill(Color32::from_rgb(14, 18, 23))
        .stroke(Stroke::new(1.0, theme::PLAY_GREEN))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("● DEINVERT")
                        .small()
                        .strong()
                        .color(theme::PLAY_GREEN),
                );
                ui.label(
                    RichText::new(deinvert.badge_text())
                        .small()
                        .monospace()
                        .color(theme::ACCENT_CYAN),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("Test")
                        .on_hover_text(
                            "Synthesize a scrambled harmonic voice burst (+123 Hz CTCSS) and descramble it live through WebAudio",
                        )
                        .clicked()
                    {
                        *test_burst = true;
                    }
                });
            });

            ui.horizontal(|ui| {
                ui.label("Preset");
                let prev_preset = deinvert.preset;
                egui::ComboBox::from_id_salt("deinvert_preset_combo")
                    .width((ui.available_width() - 4.0).max(110.0))
                    .selected_text(deinvert.preset.short_label())
                    .show_ui(ui, |ui| {
                        for p in DeinvertPreset::ALL {
                            ui.selectable_value(&mut deinvert.preset, p, p.label());
                        }
                    });
                if deinvert.preset != prev_preset {
                    if let Some(f) = deinvert.preset.carrier_hz() {
                        deinvert.carrier_hz = f;
                    }
                }
            });

            ui.horizontal(|ui| {
                ui.label("Carrier");
                let resp = ui.add(
                    egui::Slider::new(&mut deinvert.carrier_hz, 800.0..=5000.0)
                        .step_by(1.0)
                        .suffix(" Hz"),
                );
                if resp.changed() {
                    deinvert.preset = DeinvertPreset::from_carrier_hz(deinvert.carrier_hz);
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut deinvert.split_band, "Split-Band (-s)")
                    .on_hover_text(
                        "Dual-band split-point voice inversion: independently inverts [0..Split] and [Split..Carrier]",
                    );
                ui.checkbox(&mut deinvert.ctcss_highpass, "CTCSS Cut")
                    .on_hover_text(
                        "280 Hz 4th-order Butterworth high-pass before inversion so 67-254 Hz CTCSS tones do not invert into high-pitched whistles",
                    );
            });

            if deinvert.split_band {
                let max_split = (deinvert.carrier_hz - 150.0).max(400.0);
                deinvert.split_hz = deinvert.split_hz.clamp(400.0, max_split);
                ui.horizontal(|ui| {
                    ui.label("Split");
                    ui.add(
                        egui::Slider::new(&mut deinvert.split_hz, 400.0..=max_split)
                            .step_by(1.0)
                            .suffix(" Hz"),
                    );
                });
            }

            ui.horizontal(|ui| {
                ui.label("Filter");
                for q in DeinvertQuality::ALL {
                    if ui
                        .selectable_label(deinvert.quality == q, q.short_label())
                        .on_hover_text(q.hover_desc())
                        .clicked()
                    {
                        deinvert.quality = q;
                    }
                }
            });
        });
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else if max_chars <= 3 {
        s.chars().take(max_chars).collect()
    } else {
        let mut out: String = s.chars().take(max_chars - 3).collect();
        out.push_str("...");
        out
    }
}
