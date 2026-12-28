//! Browser Canvas 2D glyph rasterizer for `egui`'s unsupported-glyph fallback.
//!
//! Rasterizes symbols (`☰`, `▶`, `⏹`, `⌨`, `▾`, `↻`, `⚠`, `🔊`, etc.), emoji, and international
//! diacritics via an offscreen HTML5 2D canvas into `egui`'s font atlas when running without `eframe`.

use core::cell::RefCell;
use std::collections::HashMap;

use egui::{
    has_emoji_presentation, vec2, ColorImage, GlyphBitmap, GlyphRasterizer,
    GlyphRasterizerRequest, RasterizedGlyph, MAX_GLYPH_SIZE,
};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

const PADDING: f64 = 2.0;

struct DrawnGlyph {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    left: f64,
    ascent: f64,
    advance: f64,
}

struct BrowserCanvasGlyphs {
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    tofu_cache: HashMap<(String, u32), Option<DrawnGlyph>>,
}

impl BrowserCanvasGlyphs {
    fn new() -> Option<Self> {
        let document = web_sys::window()?.document()?;
        let canvas = document
            .create_element("canvas")
            .ok()?
            .dyn_into::<HtmlCanvasElement>()
            .ok()?;

        let opts = js_sys::Object::new();
        let _ = js_sys::Reflect::set(
            &opts,
            &JsValue::from_str("willReadFrequently"),
            &JsValue::TRUE,
        );

        let context = canvas
            .get_context_with_context_options("2d", &opts)
            .ok()
            .flatten()
            .or_else(|| canvas.get_context("2d").ok().flatten())?
            .dyn_into::<CanvasRenderingContext2d>()
            .ok()?;

        Some(Self {
            canvas,
            context,
            tofu_cache: HashMap::new(),
        })
    }

    fn rasterize(&mut self, request: &GlyphRasterizerRequest<'_>) -> Option<RasterizedGlyph> {
        let GlyphRasterizerRequest {
            cluster,
            family,
            font_size_px,
            subpixel_offset_px,
        } = request;

        if cluster.trim().is_empty() || !font_size_px.is_finite() || *font_size_px <= 0.0 {
            return None;
        }

        let text_only_family = match family {
            egui::FontFamily::Monospace => {
                "ui-monospace, \"JetBrains Mono\", \"DejaVu Sans Mono\", \"Noto Sans Mono\", \"Noto Sans Symbols 2\", \"Noto Sans Symbols\", \"DejaVu Sans\", monospace"
            }
            _ => {
                "system-ui, -apple-system, \"Segoe UI\", Roboto, \"Noto Sans\", \"DejaVu Sans\", \"Noto Sans Symbols 2\", \"Noto Sans Symbols\", \"Segoe UI Symbol\", \"Apple Symbols\", sans-serif"
            }
        };
        let emoji_fallback_family = match family {
            egui::FontFamily::Monospace => {
                "ui-monospace, monospace, \"Apple Color Emoji\", \"Segoe UI Emoji\", \"Noto Color Emoji\""
            }
            _ => {
                "system-ui, sans-serif, \"Apple Color Emoji\", \"Segoe UI Emoji\", \"Noto Color Emoji\""
            }
        };

        // Prefer monochrome vector symbol glyphs first for non-emoji codepoints (e.g. ▶, ⏹, ☰, ⌨, ⚠)
        // so egui tints them with the widget's exact SDR++ theme color instead of color-emoji boxes.
        let primary_font = if has_emoji_presentation(cluster) {
            format!("{font_size_px}px {emoji_fallback_family}")
        } else {
            format!("{font_size_px}px {text_only_family}")
        };

        let (active_font, white) = match self.draw(cluster, &primary_font, "white", *subpixel_offset_px) {
            Some(drawn) if !self.is_tofu(&drawn, &primary_font, *subpixel_offset_px) => {
                (primary_font, drawn)
            }
            _ if !has_emoji_presentation(cluster) => {
                let fallback_font = format!("{font_size_px}px {emoji_fallback_family}");
                let drawn = self.draw(cluster, &fallback_font, "white", *subpixel_offset_px)?;
                if self.is_tofu(&drawn, &fallback_font, *subpixel_offset_px) {
                    return None;
                }
                (fallback_font, drawn)
            }
            _ => return None,
        };

        let black = self.draw(cluster, &active_font, "black", *subpixel_offset_px)?;
        let is_color = detect_color_glyph(cluster, &white, &black);

        let DrawnGlyph {
            rgba,
            width,
            height,
            left,
            ascent,
            advance,
        } = white;

        Some(RasterizedGlyph {
            bitmap: GlyphBitmap {
                image: ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba),
                offset_px: vec2(-(left + PADDING) as f32, -(ascent + PADDING) as f32),
                is_color,
            },
            advance_px: advance as f32,
        })
    }

    fn is_tofu(&mut self, drawn: &DrawnGlyph, font: &str, subpixel_offset_px: f32) -> bool {
        const UNASSIGNED_CODEPOINT: &str = "\u{0378}";

        let key = (font.to_owned(), subpixel_offset_px.to_bits());
        if !self.tofu_cache.contains_key(&key) {
            let tofu = self.draw(UNASSIGNED_CODEPOINT, font, "white", subpixel_offset_px);
            self.tofu_cache.insert(key.clone(), tofu);
        }

        self.tofu_cache
            .get(&key)
            .and_then(Option::as_ref)
            .is_some_and(|tofu| {
                tofu.width == drawn.width
                    && tofu.height == drawn.height
                    && tofu.rgba == drawn.rgba
            })
    }

    fn draw(
        &self,
        text: &str,
        font: &str,
        fill_style: &str,
        subpixel_offset_px: f32,
    ) -> Option<DrawnGlyph> {
        self.context.set_font(font);
        self.context.set_text_baseline("alphabetic");
        let metrics = self.context.measure_text(text).ok()?;
        let left = metrics.actual_bounding_box_left();
        let ascent = metrics.actual_bounding_box_ascent();
        let right = metrics.actual_bounding_box_right();
        let descent = metrics.actual_bounding_box_descent();

        let width = (left + right + 2.0 * PADDING).ceil().max(1.0) as u32;
        let height = (ascent + descent + 2.0 * PADDING).ceil().max(1.0) as u32;
        if (width as usize) > MAX_GLYPH_SIZE || (height as usize) > MAX_GLYPH_SIZE {
            return None;
        }

        if self.canvas.width() < width {
            self.canvas.set_width(width);
        }
        if self.canvas.height() < height {
            self.canvas.set_height(height);
        }

        self.context
            .clear_rect(0.0, 0.0, width as f64, height as f64);
        self.context.set_font(font);
        self.context.set_text_baseline("alphabetic");
        self.context.set_fill_style_str(fill_style);
        self.context
            .fill_text(
                text,
                PADDING + left + (subpixel_offset_px as f64),
                PADDING + ascent,
            )
            .ok()?;

        let image_data = self
            .context
            .get_image_data(0.0, 0.0, width as f64, height as f64)
            .ok()?;
        let rgba = image_data.data().0;

        Some(DrawnGlyph {
            rgba,
            width,
            height,
            left,
            ascent,
            advance: metrics.width(),
        })
    }
}

fn detect_color_glyph(cluster: &str, white: &DrawnGlyph, black: &DrawnGlyph) -> bool {
    let mut monochrome_votes = 0usize;
    let mut color_votes = 0usize;

    for (w_px, b_px) in white
        .rgba
        .chunks_exact(4)
        .zip(black.rgba.chunks_exact(4))
    {
        if w_px[3] < 255 || b_px[3] < 255 {
            continue;
        }
        let max_diff = w_px[0]
            .abs_diff(b_px[0])
            .max(w_px[1].abs_diff(b_px[1]))
            .max(w_px[2].abs_diff(b_px[2]));
        if max_diff < 128 {
            color_votes += 1;
        } else {
            monochrome_votes += 1;
        }
    }

    if monochrome_votes == color_votes {
        has_emoji_presentation(cluster)
    } else {
        monochrome_votes < color_votes
    }
}

thread_local! {
    static BROWSER_CANVAS_GLYPHS: RefCell<Option<BrowserCanvasGlyphs>> = const { RefCell::new(None) };
}

pub fn browser_glyph_rasterizer() -> GlyphRasterizer {
    GlyphRasterizer::new("tekksdr::canvas_glyphs", |request| {
        BROWSER_CANVAS_GLYPHS.with(|slot| {
            let mut guard = slot.borrow_mut();
            if guard.is_none() {
                *guard = BrowserCanvasGlyphs::new();
            }
            guard.as_mut()?.rasterize(request)
        })
    })
}
