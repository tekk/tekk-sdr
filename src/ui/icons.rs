//! Unified monochromatic vector icon set for TekkSDR panels, sidebar controls, and buttons.
//!
//! Draws crisp anti-aliased 2D geometry directly via `egui::Painter` using the active
//! widget foreground stroke (`ui.style().interact(&resp).fg_stroke.color`) so all sidebar
//! and dialog icons share identical stroke weight, sizing, and monochrome appearance
//! without relying on multi-color OS/Noto emoji bitmaps.

use egui::{
    pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke,
    StrokeKind, TextStyle, Ui, Vec2, WidgetInfo,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconGlyph {
    SpeakerOn,
    SpeakerMuted,
    Refresh,
    Cross,
    RecordCircle,
    StopSquare,
    PlayTriangle,
    Detach,
    Dock,
    Keyboard,
    Fullscreen,
}

/// Paints a crisp monochrome section-header collapse chevron (`open` = down, `!open` = right).
pub fn paint_chevron(painter: &Painter, center: Pos2, open: bool, color: Color32) {
    let pts = if open {
        vec![
            pos2(center.x - 3.6, center.y - 1.8),
            pos2(center.x + 3.6, center.y - 1.8),
            pos2(center.x, center.y + 2.4),
        ]
    } else {
        vec![
            pos2(center.x - 1.8, center.y - 3.6),
            pos2(center.x + 2.4, center.y),
            pos2(center.x - 1.8, center.y + 3.6),
        ]
    };
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Paints a single monochromatic vector glyph centered inside `rect` with `fg` color.
pub fn paint_glyph(painter: &Painter, rect: Rect, glyph: IconGlyph, fg: Color32) {
    let c = rect.center();
    let compact = rect.height() < 19.0;
    let sw = if compact { 1.45 } else { 1.55 };
    let stroke = Stroke::new(sw, fg);

    match glyph {
        IconGlyph::SpeakerOn | IconGlyph::SpeakerMuted => {
            let sx = c.x - 1.0;
            let cone = vec![
                pos2(sx - 5.2, c.y - 2.1),
                pos2(sx - 2.7, c.y - 2.1),
                pos2(sx + 0.5, c.y - 4.8),
                pos2(sx + 0.5, c.y + 4.8),
                pos2(sx - 2.7, c.y + 2.1),
                pos2(sx - 5.2, c.y + 2.1),
            ];
            painter.add(Shape::closed_line(cone, stroke));

            if glyph == IconGlyph::SpeakerOn {
                let ac = pos2(sx + 1.0, c.y);
                let arc1 = arc_points(ac, 2.7, -0.72, 0.72, 7);
                let arc2 = arc_points(ac, 5.0, -0.80, 0.80, 9);
                painter.add(Shape::line(arc1, Stroke::new(1.4, fg)));
                painter.add(Shape::line(arc2, Stroke::new(1.4, fg)));
            } else {
                let mx = sx + 4.3;
                let r = 2.25;
                painter.line_segment([pos2(mx - r, c.y - r), pos2(mx + r, c.y + r)], stroke);
                painter.line_segment([pos2(mx - r, c.y + r), pos2(mx + r, c.y - r)], stroke);
            }
        }

        IconGlyph::Refresh => {
            let r = if compact { 3.5 } else { 4.2 };
            let start = 0.85_f32; // ~49 deg (lower-right)
            let end = std::f32::consts::TAU - 0.32; // ~342 deg (upper-right)
            let pts = arc_points(c, r, start, end, 16);
            painter.add(Shape::line(pts, stroke));

            let tip = pos2(c.x + r * end.cos(), c.y + r * end.sin());
            // Clockwise unit tangent & outward unit normal at `end`
            let tx = -end.sin();
            let ty = end.cos();
            let nx = end.cos();
            let ny = end.sin();
            let wing_back = if compact { 2.2 } else { 2.6 };
            let wing_spread = if compact { 1.7 } else { 2.0 };
            let w1 = pos2(
                tip.x - wing_back * tx - wing_spread * nx,
                tip.y - wing_back * ty - wing_spread * ny,
            );
            let w2 = pos2(
                tip.x - wing_back * tx + wing_spread * nx,
                tip.y - wing_back * ty + wing_spread * ny,
            );
            painter.add(Shape::line(vec![w1, tip, w2], stroke));
        }

        IconGlyph::Cross => {
            let r = if compact { 3.3 } else { 4.0 };
            let cross_stroke = Stroke::new(if compact { 1.5 } else { 1.6 }, fg);
            painter.line_segment([pos2(c.x - r, c.y - r), pos2(c.x + r, c.y + r)], cross_stroke);
            painter.line_segment([pos2(c.x - r, c.y + r), pos2(c.x + r, c.y - r)], cross_stroke);
        }

        IconGlyph::RecordCircle => {
            let r = if compact { 3.1 } else { 3.6 };
            painter.circle_filled(c, r, fg);
        }

        IconGlyph::StopSquare => {
            let half = if compact { 3.0 } else { 3.5 };
            let sq = Rect::from_center_size(c, vec2(half * 2.0, half * 2.0));
            painter.rect_filled(sq, CornerRadius::ZERO, fg);
        }

        IconGlyph::PlayTriangle => {
            let h = if compact { 3.4 } else { 4.0 };
            let pts = vec![
                pos2(c.x - h * 0.65, c.y - h),
                pos2(c.x + h * 1.05, c.y),
                pos2(c.x - h * 0.65, c.y + h),
            ];
            painter.add(Shape::convex_polygon(pts, fg, Stroke::NONE));
        }

        IconGlyph::Detach => {
            let s = if compact { 3.3 } else { 3.8 };
            let thin = Stroke::new(1.35, fg);
            // Open window frame (left, bottom, partial top & right)
            let box_pts = vec![
                pos2(c.x + 0.4, c.y - s + 1.0),
                pos2(c.x - s, c.y - s + 1.0),
                pos2(c.x - s, c.y + s),
                pos2(c.x + s - 1.0, c.y + s),
                pos2(c.x + s - 1.0, c.y - 0.4),
            ];
            painter.add(Shape::line(box_pts, thin));
            // Pop-out diagonal arrow to top-right
            let tip = pos2(c.x + s, c.y - s);
            painter.line_segment([pos2(c.x - 0.6, c.y + 0.6), tip], thin);
            painter.add(Shape::line(
                vec![pos2(tip.x - 2.6, tip.y), tip, pos2(tip.x, tip.y + 2.6)],
                thin,
            ));
        }

        IconGlyph::Dock => {
            let s = if compact { 3.3 } else { 3.8 };
            let thin = Stroke::new(1.35, fg);
            let box_pts = vec![
                pos2(c.x + 0.4, c.y - s + 1.0),
                pos2(c.x - s, c.y - s + 1.0),
                pos2(c.x - s, c.y + s),
                pos2(c.x + s - 1.0, c.y + s),
                pos2(c.x + s - 1.0, c.y - 0.4),
            ];
            painter.add(Shape::line(box_pts, thin));
            // Inward diagonal arrow to bottom-left inside window
            let tip = pos2(c.x - 1.0, c.y + 1.0);
            painter.line_segment([pos2(c.x + s, c.y - s), tip], thin);
            painter.add(Shape::line(
                vec![pos2(tip.x + 2.6, tip.y), tip, pos2(tip.x, tip.y - 2.6)],
                thin,
            ));
        }

        IconGlyph::Keyboard => {
            let body = Rect::from_center_size(c, vec2(13.2, 8.8));
            painter.rect_stroke(
                body,
                CornerRadius::same(1),
                Stroke::new(1.3, fg),
                StrokeKind::Inside,
            );
            for col in 0..4 {
                let kx = c.x - 3.6 + (col as f32) * 2.4;
                painter.circle_filled(pos2(kx, c.y - 1.6), 0.7, fg);
                painter.circle_filled(pos2(kx, c.y + 0.2), 0.7, fg);
            }
            painter.line_segment(
                [pos2(c.x - 2.8, c.y + 2.2), pos2(c.x + 2.8, c.y + 2.2)],
                Stroke::new(1.2, fg),
            );
        }

        IconGlyph::Fullscreen => {
            let rx = 4.2;
            let ry = 3.6;
            let arm = 2.2;
            let thin = Stroke::new(1.4, fg);
            // Four corner brackets
            painter.add(Shape::line(
                vec![
                    pos2(c.x - rx, c.y - ry + arm),
                    pos2(c.x - rx, c.y - ry),
                    pos2(c.x - rx + arm, c.y - ry),
                ],
                thin,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(c.x + rx - arm, c.y - ry),
                    pos2(c.x + rx, c.y - ry),
                    pos2(c.x + rx, c.y - ry + arm),
                ],
                thin,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(c.x - rx, c.y + ry - arm),
                    pos2(c.x - rx, c.y + ry),
                    pos2(c.x - rx + arm, c.y + ry),
                ],
                thin,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(c.x + rx - arm, c.y + ry),
                    pos2(c.x + rx, c.y + ry),
                    pos2(c.x + rx, c.y + ry - arm),
                ],
                thin,
            ));
        }
    }
}

/// Renders an icon-only button using the standard monochrome widget foreground stroke.
pub fn icon_button(ui: &mut Ui, glyph: IconGlyph, min_size: Vec2, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let resp = ui.add(egui::Button::new("").min_size(min_size));
        if ui.is_rect_visible(resp.rect) {
            let fg = ui.style().interact(&resp).fg_stroke.color;
            paint_glyph(ui.painter(), resp.rect, glyph, fg);
        }
        resp
    })
    .inner
}

/// Convenience wrapper for the Audio speaker / mute toggle button.
pub fn speaker_button(ui: &mut Ui, muted: bool, min_size: Vec2) -> Response {
    let glyph = if muted {
        IconGlyph::SpeakerMuted
    } else {
        IconGlyph::SpeakerOn
    };
    icon_button(ui, glyph, min_size, true)
}

/// Convenience wrapper for refresh buttons across Source and Frequency Manager.
pub fn refresh_button(ui: &mut Ui, min_size: Vec2, enabled: bool) -> Response {
    icon_button(ui, IconGlyph::Refresh, min_size, enabled)
}

/// Convenience wrapper for disconnect / abort cross buttons.
pub fn cross_button(ui: &mut Ui, min_size: Vec2, enabled: bool) -> Response {
    icon_button(ui, IconGlyph::Cross, min_size, enabled)
}

/// Renders the top-bar Play / Stop transport button using pure flat vector shapes only:
/// - Idle: solid green triangle (`play_color`), zero outline, zero shadow
/// - Running: solid red square (`stop_color`), zero outline, zero shadow
/// - Connecting: three flat amber dots (`connecting_color`), zero outline, zero shadow
pub fn play_stop_button(
    ui: &mut Ui,
    is_running: bool,
    is_connecting: bool,
    min_size: Vec2,
    play_color: Color32,
    stop_color: Color32,
    connecting_color: Color32,
) -> Response {
    let resp = ui.add(egui::Button::new("").min_size(min_size));
    if ui.is_rect_visible(resp.rect) {
        let painter = ui.painter();
        let c = resp.rect.center();
        let large = min_size.y >= 32.0;
        if is_connecting {
            let r = if large { 1.8 } else { 1.5 };
            let step = if large { 5.0 } else { 4.2 };
            for dx in [-step, 0.0, step] {
                painter.circle_filled(pos2(c.x + dx, c.y), r, connecting_color);
            }
        } else if is_running {
            let half = if large { 6.0 } else { 5.0 };
            let sq = Rect::from_center_size(c, vec2(half * 2.0, half * 2.0));
            painter.rect_filled(sq, CornerRadius::ZERO, stop_color);
        } else {
            let (left_dx, right_dx, half_h) = if large {
                (4.8, 7.0, 6.8)
            } else {
                (4.0, 5.8, 5.6)
            };
            let pts = vec![
                pos2(c.x - left_dx, c.y - half_h),
                pos2(c.x + right_dx, c.y),
                pos2(c.x - left_dx, c.y + half_h),
            ];
            painter.add(Shape::convex_polygon(pts, play_color, Stroke::NONE));
        }
    }
    resp
}

/// Renders an icon + text label button matching `egui::Button` framing and padding,
/// with an optional explicit fill color for the vector icon (e.g. green Play / red Stop).
pub fn icon_text_button_colored(
    ui: &mut Ui,
    glyph: IconGlyph,
    icon_color: Option<Color32>,
    label: &str,
    small: bool,
    enabled: bool,
) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let text_style = if small {
            TextStyle::Small
        } else {
            TextStyle::Button
        };
        let font_id = text_style.resolve(ui.style());
        let pad = if small {
            vec2(5.0, 2.0)
        } else {
            ui.spacing().button_padding
        };
        let icon_w = if small { 11.0 } else { 13.0 };
        let gap = if small { 4.0 } else { 5.0 };

        let galley =
            ui.painter()
                .layout_no_wrap(label.to_string(), font_id.clone(), Color32::WHITE);
        let min_h = if small {
            18.0
        } else {
            ui.spacing().interact_size.y
        };
        let size = vec2(
            pad.x * 2.0 + icon_w + gap + galley.size().x,
            (galley.size().y + pad.y * 2.0).max(min_h),
        );

        let sense = if ui.is_enabled() {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, resp) = ui.allocate_exact_size(size, sense);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));

        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact(&resp);
            ui.painter().rect(
                rect.expand(visuals.expansion),
                visuals.corner_radius,
                visuals.weak_bg_fill,
                visuals.bg_stroke,
                StrokeKind::Inside,
            );
            let fg = visuals.fg_stroke.color;
            let glyph_col = icon_color.unwrap_or(fg);
            let icon_rect =
                Rect::from_min_size(pos2(rect.left() + pad.x, rect.top()), vec2(icon_w, rect.height()));
            paint_glyph(ui.painter(), icon_rect, glyph, glyph_col);

            let text_pos = pos2(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            );
            let colored_galley = ui.painter().layout_no_wrap(label.to_string(), font_id, fg);
            ui.painter().galley(text_pos, colored_galley, fg);
        }

        resp
    })
    .inner
}

/// Renders a monochrome icon + text label button matching `egui::Button` framing and padding.
pub fn icon_text_button(
    ui: &mut Ui,
    glyph: IconGlyph,
    label: &str,
    small: bool,
    enabled: bool,
) -> Response {
    icon_text_button_colored(ui, glyph, None, label, small, enabled)
}

fn arc_points(center: Pos2, radius: f32, start_rad: f32, end_rad: f32, steps: usize) -> Vec<Pos2> {
    let n = steps.max(2);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let a = start_rad + (end_rad - start_rad) * t;
            pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_monochrome_icons_and_buttons() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = speaker_button(ui, false, vec2(28.0, 20.0));
                let _ = speaker_button(ui, true, vec2(28.0, 20.0));
                let _ = refresh_button(ui, vec2(24.0, 20.0), true);
                let _ = refresh_button(ui, vec2(22.0, 18.0), false);
                let _ = cross_button(ui, vec2(24.0, 20.0), true);
                let _ = play_stop_button(
                    ui,
                    false,
                    false,
                    vec2(36.0, 34.0),
                    Color32::GREEN,
                    Color32::RED,
                    Color32::YELLOW,
                );
                let _ = play_stop_button(
                    ui,
                    true,
                    false,
                    vec2(36.0, 34.0),
                    Color32::GREEN,
                    Color32::RED,
                    Color32::YELLOW,
                );
                let _ = icon_button(ui, IconGlyph::Keyboard, vec2(26.0, 30.0), true);
                let _ = icon_button(ui, IconGlyph::Fullscreen, vec2(26.0, 30.0), true);
                let _ = icon_text_button(ui, IconGlyph::RecordCircle, "Record", false, true);
                let _ = icon_text_button(
                    ui,
                    IconGlyph::StopSquare,
                    "Stop & Download WAV",
                    false,
                    true,
                );
                let _ = icon_text_button(ui, IconGlyph::PlayTriangle, "Play", false, true);
                let _ = icon_text_button(ui, IconGlyph::Detach, "Detach", true, true);
                let _ = icon_text_button(ui, IconGlyph::Dock, "Dock", true, true);
                paint_chevron(ui.painter(), pos2(20.0, 20.0), true, Color32::WHITE);
                paint_chevron(ui.painter(), pos2(40.0, 20.0), false, Color32::WHITE);
            });
        });
        out.textures_delta.clear();
    }
}
