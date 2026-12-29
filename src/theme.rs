use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, Style, TextStyle, Ui, Visuals};

// Authentic SDR++ Default Dark (Dear ImGui) palette
pub const BG_CANVAS: Color32 = Color32::from_rgb(10, 12, 15);
pub const BG_PANEL: Color32 = Color32::from_rgb(23, 25, 29);
pub const BG_SUBPANEL: Color32 = Color32::from_rgb(19, 21, 24);
pub const BG_WIDGET: Color32 = Color32::from_rgb(34, 38, 44);
pub const BG_WIDGET_HOVER: Color32 = Color32::from_rgb(46, 53, 62);
pub const BG_WIDGET_ACTIVE: Color32 = Color32::from_rgb(56, 68, 82);

pub const HEADER_BG: Color32 = Color32::from_rgb(40, 56, 75);
pub const HEADER_BG_HOVER: Color32 = Color32::from_rgb(50, 70, 94);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(44, 49, 58);

pub const ACCENT_BLUE: Color32 = Color32::from_rgb(58, 118, 171);
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(88, 212, 255);
pub const FFT_FILL: Color32 = Color32::from_rgba_premultiplied(24, 92, 150, 82);
pub const PEAK_HOLD_COLOR: Color32 = Color32::from_rgba_premultiplied(220, 170, 60, 165);

pub const VFO_NEEDLE: Color32 = Color32::from_rgb(255, 62, 62);
pub const PASSBAND_FILL: Color32 = Color32::from_rgba_premultiplied(36, 44, 52, 42);
pub const PASSBAND_BORDER: Color32 = Color32::from_rgba_premultiplied(125, 200, 240, 165);

pub const PLAY_GREEN: Color32 = Color32::from_rgb(46, 176, 86);
pub const STOP_RED: Color32 = Color32::from_rgb(214, 68, 68);
pub const WARN_AMBER: Color32 = Color32::from_rgb(235, 168, 52);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(225, 230, 237);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(138, 148, 163);
pub const TEXT_DIM_DIGIT: Color32 = Color32::from_rgb(64, 72, 84);
pub const GRID_MAJOR: Color32 = Color32::from_rgb(33, 39, 48);
pub const GRID_MINOR: Color32 = Color32::from_rgb(21, 25, 31);

/// Shared left Y-axis gutter width so Spectrum and Waterfall frequency X coordinates align 1:1.
pub const AXIS_LEFT_GUTTER: f32 = 48.0;

pub fn apply_sdrpp_dark_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    let cr = CornerRadius::same(2);
    visuals.window_fill = BG_PANEL;
    visuals.panel_fill = BG_PANEL;
    visuals.faint_bg_color = BG_SUBPANEL;
    visuals.extreme_bg_color = Color32::from_rgb(13, 15, 18);
    visuals.window_stroke = Stroke::new(1.0, BORDER_SUBTLE);

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = cr;

    visuals.widgets.inactive.bg_fill = BG_WIDGET;
    visuals.widgets.inactive.weak_bg_fill = BG_WIDGET;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = cr;

    visuals.widgets.hovered.bg_fill = BG_WIDGET_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_WIDGET_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_BLUE);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = cr;

    visuals.widgets.active.bg_fill = ACCENT_BLUE;
    visuals.widgets.active.weak_bg_fill = ACCENT_BLUE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_CYAN);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = cr;

    visuals.widgets.open.bg_fill = BG_WIDGET_ACTIVE;
    visuals.widgets.open.weak_bg_fill = BG_WIDGET_ACTIVE;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT_BLUE);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.open.corner_radius = cr;

    visuals.selection.bg_fill = ACCENT_BLUE;
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(6.0, 4.0);
    style.spacing.button_padding = egui::vec2(7.0, 3.0);
    style.spacing.window_margin = Margin::same(6);
    style.spacing.slider_width = 135.0;

    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(14.0, FontFamily::Proportional),
    );

    ctx.set_global_style(style);
}

/// Renders an authentic SDR++ full-width steel-blue Dear ImGui module header (`▼ Module Name`)
/// with persistent open/closed state and framed content body.
pub fn sdrpp_module_section(
    ui: &mut Ui,
    id_salt: &str,
    title: &str,
    open: &mut bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    let id = ui.make_persistent_id(id_salt);
    let _ = id;
    let avail_w = ui.available_width();
    let header_h = 22.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(avail_w, header_h), egui::Sense::click());
    if resp.clicked() {
        *open = !*open;
    }

    let bg = if resp.hovered() {
        HEADER_BG_HOVER
    } else {
        HEADER_BG
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(2),
        bg,
        Stroke::new(1.0, Color32::from_rgb(56, 78, 104)),
        egui::StrokeKind::Inside,
    );

    crate::ui::icons::paint_chevron(
        ui.painter(),
        egui::pos2(rect.left() + 12.0, rect.center().y),
        *open,
        TEXT_PRIMARY,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 21.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::new(12.5, FontFamily::Proportional),
        Color32::WHITE,
    );

    if *open {
        egui::Frame::new()
            .fill(BG_SUBPANEL)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(8, 6))
            .corner_radius(CornerRadius::same(2))
            .show(ui, |ui| {
                ui.set_min_width((avail_w - 18.0).max(40.0));
                add_contents(ui);
            });
    }
    ui.add_space(3.0);
}

pub fn format_freq_mhz(freq_hz: u64) -> String {
    format!("{:.6} MHz", freq_hz as f64 / 1_000_000.0)
}
