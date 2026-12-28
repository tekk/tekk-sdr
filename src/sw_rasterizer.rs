use std::collections::HashMap;

use egui::epaint::{ClippedPrimitive, ImageDelta, Primitive, Vertex, WHITE_UV};
use egui::{Color32, Pos2, Rect, TextureFilter, TextureId, TextureOptions, TexturesDelta};

struct SwTexture {
    width: usize,
    height: usize,
    options: TextureOptions,
    /// Premultiplied sRGBA pixels (`width * height`).
    pixels: Vec<[u8; 4]>,
}

impl SwTexture {
    #[inline]
    fn sample(&self, u: f32, v: f32) -> [u8; 4] {
        if self.width == 0 || self.height == 0 || self.pixels.is_empty() {
            return [255, 255, 255, 255];
        }
        match self.options.magnification {
            TextureFilter::Nearest => self.sample_nearest(u, v),
            TextureFilter::Linear => self.sample_bilinear(u, v),
        }
    }

    #[inline]
    fn sample_nearest(&self, u: f32, v: f32) -> [u8; 4] {
        let x = (u * (self.width as f32)).floor() as isize;
        let y = (v * (self.height as f32)).floor() as isize;
        let cx = x.clamp(0, (self.width - 1) as isize) as usize;
        let cy = y.clamp(0, (self.height - 1) as isize) as usize;
        self.pixels[cy * self.width + cx]
    }

    #[inline]
    fn sample_bilinear(&self, u: f32, v: f32) -> [u8; 4] {
        let fx = u * (self.width as f32) - 0.5;
        let fy = v * (self.height as f32) - 0.5;
        let x0 = fx.floor() as isize;
        let y0 = fy.floor() as isize;
        let wx = ((fx - (x0 as f32)) * 256.0) as u32;
        let wy = ((fy - (y0 as f32)) * 256.0) as u32;

        let max_x = (self.width - 1) as isize;
        let max_y = (self.height - 1) as isize;
        let cx0 = x0.clamp(0, max_x) as usize;
        let cy0 = y0.clamp(0, max_y) as usize;

        if wx == 0 && wy == 0 {
            return self.pixels[cy0 * self.width + cx0];
        }

        let cx1 = (x0 + 1).clamp(0, max_x) as usize;
        let cy1 = (y0 + 1).clamp(0, max_y) as usize;

        let p00 = self.pixels[cy0 * self.width + cx0];
        let p10 = self.pixels[cy0 * self.width + cx1];
        let p01 = self.pixels[cy1 * self.width + cx0];
        let p11 = self.pixels[cy1 * self.width + cx1];

        let iwx = 256 - wx;
        let iwy = 256 - wy;
        let w00 = iwx * iwy;
        let w10 = wx * iwy;
        let w01 = iwx * wy;
        let w11 = wx * wy;

        [
            (((p00[0] as u32) * w00
                + (p10[0] as u32) * w10
                + (p01[0] as u32) * w01
                + (p11[0] as u32) * w11
                + 32768)
                >> 16) as u8,
            (((p00[1] as u32) * w00
                + (p10[1] as u32) * w10
                + (p01[1] as u32) * w01
                + (p11[1] as u32) * w11
                + 32768)
                >> 16) as u8,
            (((p00[2] as u32) * w00
                + (p10[2] as u32) * w10
                + (p01[2] as u32) * w01
                + (p11[2] as u32) * w11
                + 32768)
                >> 16) as u8,
            (((p00[3] as u32) * w00
                + (p10[3] as u32) * w10
                + (p01[3] as u32) * w01
                + (p11[3] as u32) * w11
                + 32768)
                >> 16) as u8,
        ]
    }
}

/// Pure-Rust software rasterizer for `egui` meshes and textures, matching `egui_glow`'s
/// gamma-space premultiplied Porter-Duff `SRC_OVER` pipeline for environments without WebGL.
pub struct SoftwareRasterizer {
    textures: HashMap<TextureId, SwTexture>,
    width: usize,
    height: usize,
    /// Opaque RGBA8 framebuffer (`width * height * 4` bytes) ready for HTML5 `ImageData`.
    framebuffer: Vec<u8>,
}

impl Default for SoftwareRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftwareRasterizer {
    pub const MAX_TEXTURE_SIDE: usize = 4096;

    pub fn new() -> Self {
        Self {
            textures: HashMap::new(),
            width: 0,
            height: 0,
            framebuffer: Vec::new(),
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn framebuffer(&self) -> &[u8] {
        &self.framebuffer
    }

    pub fn apply_textures_delta(&mut self, delta: &mut TexturesDelta) {
        for (id, deltas) in delta.set.drain() {
            for img_delta in deltas {
                self.update_texture(id, &img_delta);
            }
        }
        for id in delta.free.drain() {
            self.textures.remove(&id);
        }
    }

    fn update_texture(&mut self, id: TextureId, delta: &ImageDelta) {
        let egui::ImageData::Color(image) = &delta.image;
        let [w, h] = image.resolution();
        let src_pixels = image.pixels();

        if let Some([ox, oy]) = delta.pos {
            if let Some(tex) = self.textures.get_mut(&id) {
                tex.options = delta.options;
                let max_rows = h.min(tex.height.saturating_sub(oy));
                let max_cols = w.min(tex.width.saturating_sub(ox));
                for row in 0..max_rows {
                    let dst_base = (oy + row) * tex.width + ox;
                    let src_base = row * w;
                    for col in 0..max_cols {
                        tex.pixels[dst_base + col] = src_pixels[src_base + col].to_array();
                    }
                }
            }
        } else {
            let pixels: Vec<[u8; 4]> = src_pixels.iter().map(Color32::to_array).collect();
            self.textures.insert(
                id,
                SwTexture {
                    width: w,
                    height: h,
                    options: delta.options,
                    pixels,
                },
            );
        }
    }

    pub fn render_frame(
        &mut self,
        width: usize,
        height: usize,
        clear_color: Color32,
        clipped_primitives: &[ClippedPrimitive],
        pixels_per_point: f32,
    ) -> &[u8] {
        let width = width.max(1);
        let height = height.max(1);
        let needed = width * height * 4;
        if self.width != width || self.height != height || self.framebuffer.len() != needed {
            self.width = width;
            self.height = height;
            self.framebuffer.resize(needed, 255);
        }

        // Fast opaque clear
        let [cr, cg, cb, _] = clear_color.to_array();
        let clear_px = [cr, cg, cb, 255u8];
        for px in self.framebuffer.chunks_exact_mut(4) {
            px.copy_from_slice(&clear_px);
        }

        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in clipped_primitives
        {
            let Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            if mesh.indices.len() < 3 || mesh.vertices.is_empty() {
                continue;
            }

            let clip = ScissorBox::from_rect(*clip_rect, pixels_per_point, width, height);
            if clip.is_empty() {
                continue;
            }

            let tex = self.textures.get(&mesh.texture_id);
            for tri in mesh.indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 >= mesh.vertices.len()
                    || i1 >= mesh.vertices.len()
                    || i2 >= mesh.vertices.len()
                {
                    continue;
                }
                rasterize_triangle(
                    &mut self.framebuffer,
                    width,
                    clip,
                    pixels_per_point,
                    mesh.vertices[i0],
                    mesh.vertices[i1],
                    mesh.vertices[i2],
                    tex,
                );
            }
        }

        &self.framebuffer
    }
}

#[derive(Clone, Copy)]
struct ScissorBox {
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
}

impl ScissorBox {
    fn from_rect(rect: Rect, ppp: f32, fb_w: usize, fb_h: usize) -> Self {
        let min_x = (rect.min.x * ppp).floor().max(0.0) as i32;
        let min_y = (rect.min.y * ppp).floor().max(0.0) as i32;
        let max_x = ((rect.max.x * ppp).ceil() as i32).min(fb_w as i32);
        let max_y = ((rect.max.y * ppp).ceil() as i32).min(fb_h as i32);
        Self {
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.min_x >= self.max_x || self.min_y >= self.max_y
    }
}

#[inline(always)]
fn mul_u8(a: u32, b: u32) -> u32 {
    ((a * b + 128) * 257) >> 16
}

#[inline(always)]
fn blend_premultiplied(fb: &mut [u8], idx: usize, src: [u8; 4]) {
    let sa = src[3] as u32;
    if sa == 0 {
        // Handle rare additive glow vertices where rgb > 0 even when alpha == 0
        if (src[0] | src[1] | src[2]) != 0 {
            fb[idx] = fb[idx].saturating_add(src[0]);
            fb[idx + 1] = fb[idx + 1].saturating_add(src[1]);
            fb[idx + 2] = fb[idx + 2].saturating_add(src[2]);
        }
        return;
    }
    if sa == 255 {
        fb[idx] = src[0];
        fb[idx + 1] = src[1];
        fb[idx + 2] = src[2];
        fb[idx + 3] = 255;
        return;
    }
    let inv_a = 255 - sa;
    let dr = fb[idx] as u32;
    let dg = fb[idx + 1] as u32;
    let db = fb[idx + 2] as u32;
    fb[idx] = ((src[0] as u32) + mul_u8(dr, inv_a)).min(255) as u8;
    fb[idx + 1] = ((src[1] as u32) + mul_u8(dg, inv_a)).min(255) as u8;
    fb[idx + 2] = ((src[2] as u32) + mul_u8(db, inv_a)).min(255) as u8;
    fb[idx + 3] = 255;
}

#[inline]
fn is_white_uv(uv: Pos2) -> bool {
    (uv.x - WHITE_UV.x).abs() <= 1e-6 && (uv.y - WHITE_UV.y).abs() <= 1e-6
}

#[allow(clippy::too_many_arguments)]
fn rasterize_triangle(
    fb: &mut [u8],
    fb_width: usize,
    clip: ScissorBox,
    ppp: f32,
    v0: Vertex,
    mut v1: Vertex,
    mut v2: Vertex,
    tex: Option<&SwTexture>,
) {
    // Convert logical vertex positions to 28.4 fixed-point physical pixels
    let scale4 = ppp * 16.0;
    let x0 = (v0.pos.x * scale4).round() as i64;
    let y0 = (v0.pos.y * scale4).round() as i64;
    let mut x1 = (v1.pos.x * scale4).round() as i64;
    let mut y1 = (v1.pos.y * scale4).round() as i64;
    let mut x2 = (v2.pos.x * scale4).round() as i64;
    let mut y2 = (v2.pos.y * scale4).round() as i64;

    // egui does not enforce a consistent triangle winding order (backface culling is disabled).
    let mut area2 = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
    if area2 == 0 {
        return;
    }
    if area2 < 0 {
        core::mem::swap(&mut v1, &mut v2);
        core::mem::swap(&mut x1, &mut x2);
        core::mem::swap(&mut y1, &mut y2);
        area2 = -area2;
    }

    // Bounding box in integer pixel coordinates intersected with scissor rect
    let min_x = ((x0.min(x1).min(x2) + 7) >> 4).max(clip.min_x as i64) as i32;
    let min_y = ((y0.min(y1).min(y2) + 7) >> 4).max(clip.min_y as i64) as i32;
    let max_x = (((x0.max(x1).max(x2) + 8) >> 4) as i32).min(clip.max_x);
    let max_y = (((y0.max(y1).max(y2) + 8) >> 4) as i32).min(clip.max_y);

    if min_x >= max_x || min_y >= max_y {
        return;
    }

    // Directed edges in 28.4 fixed-point:
    // w0 tests edge v1 -> v2 (barycentric weight for v0)
    // w1 tests edge v2 -> v0 (barycentric weight for v1)
    // w2 tests edge v0 -> v1 (barycentric weight for v2)
    let dx12 = x2 - x1;
    let dy12 = y2 - y1;
    let dx20 = x0 - x2;
    let dy20 = y0 - y2;
    let dx01 = x1 - x0;
    let dy01 = y1 - y0;

    // Top-left fill rule bias: 0 for top/left edges, -1 otherwise
    let bias0: i64 = if dy12 < 0 || (dy12 == 0 && dx12 > 0) {
        0
    } else {
        -1
    };
    let bias1: i64 = if dy20 < 0 || (dy20 == 0 && dx20 > 0) {
        0
    } else {
        -1
    };
    let bias2: i64 = if dy01 < 0 || (dy01 == 0 && dx01 > 0) {
        0
    } else {
        -1
    };

    // Evaluate at top-left pixel center (min_x + 0.5, min_y + 0.5) => (min_x * 16 + 8, min_y * 16 + 8)
    let start_px = (min_x as i64) * 16 + 8;
    let start_py = (min_y as i64) * 16 + 8;

    let mut row_w0 = dx12 * (start_py - y1) - dy12 * (start_px - x1) + bias0;
    let mut row_w1 = dx20 * (start_py - y2) - dy20 * (start_px - x2) + bias1;
    let mut row_w2 = dx01 * (start_py - y0) - dy01 * (start_px - x0) + bias2;

    let step_x0 = -16 * dy12;
    let step_x1 = -16 * dy20;
    let step_x2 = -16 * dy01;

    let step_y0 = 16 * dx12;
    let step_y1 = 16 * dx20;
    let step_y2 = 16 * dx01;

    let untextured = tex.is_none()
        || (is_white_uv(v0.uv) && is_white_uv(v1.uv) && is_white_uv(v2.uv));
    let flat_color = v0.color == v1.color && v1.color == v2.color;

    // Fast path 1: Flat-colored untextured triangle (majority of egui UI shapes & strokes)
    if untextured && flat_color {
        let c = v0.color.to_array();
        if c[3] == 0 && (c[0] | c[1] | c[2]) == 0 {
            return;
        }
        for py in min_y..max_y {
            let mut w0 = row_w0;
            let mut w1 = row_w1;
            let mut w2 = row_w2;
            let row_offset = (py as usize) * fb_width;
            for px in min_x..max_x {
                if (w0 | w1 | w2) >= 0 {
                    blend_premultiplied(fb, (row_offset + (px as usize)) * 4, c);
                }
                w0 += step_x0;
                w1 += step_x1;
                w2 += step_x2;
            }
            row_w0 += step_y0;
            row_w1 += step_y1;
            row_w2 += step_y2;
        }
        return;
    }

    let inv_area = 1.0 / (area2 as f32);
    let c0 = v0.color.to_array();
    let c1 = v1.color.to_array();
    let c2 = v2.color.to_array();

    // Fast path 2: Untextured vertex-interpolated triangle (AA fringes & gradient fills)
    if untextured {
        for py in min_y..max_y {
            let mut w0 = row_w0;
            let mut w1 = row_w1;
            let mut w2 = row_w2;
            let row_offset = (py as usize) * fb_width;
            for px in min_x..max_x {
                if (w0 | w1 | w2) >= 0 {
                    let b0 = ((w0 - bias0) as f32) * inv_area;
                    let b1 = ((w1 - bias1) as f32) * inv_area;
                    let b2 = (1.0 - b0 - b1).max(0.0);
                    let src = [
                        ((c0[0] as f32) * b0 + (c1[0] as f32) * b1 + (c2[0] as f32) * b2 + 0.5)
                            .clamp(0.0, 255.0) as u8,
                        ((c0[1] as f32) * b0 + (c1[1] as f32) * b1 + (c2[1] as f32) * b2 + 0.5)
                            .clamp(0.0, 255.0) as u8,
                        ((c0[2] as f32) * b0 + (c1[2] as f32) * b1 + (c2[2] as f32) * b2 + 0.5)
                            .clamp(0.0, 255.0) as u8,
                        ((c0[3] as f32) * b0 + (c1[3] as f32) * b1 + (c2[3] as f32) * b2 + 0.5)
                            .clamp(0.0, 255.0) as u8,
                    ];
                    blend_premultiplied(fb, (row_offset + (px as usize)) * 4, src);
                }
                w0 += step_x0;
                w1 += step_x1;
                w2 += step_x2;
            }
            row_w0 += step_y0;
            row_w1 += step_y1;
            row_w2 += step_y2;
        }
        return;
    }

    // General path: Textured triangle (font glyphs & circular waterfall texture)
    let Some(texture) = tex else {
        return;
    };
    for py in min_y..max_y {
        let mut w0 = row_w0;
        let mut w1 = row_w1;
        let mut w2 = row_w2;
        let row_offset = (py as usize) * fb_width;
        for px in min_x..max_x {
            if (w0 | w1 | w2) >= 0 {
                let b0 = ((w0 - bias0) as f32) * inv_area;
                let b1 = ((w1 - bias1) as f32) * inv_area;
                let b2 = 1.0 - b0 - b1;

                let u = v0.uv.x * b0 + v1.uv.x * b1 + v2.uv.x * b2;
                let v = v0.uv.y * b0 + v1.uv.y * b1 + v2.uv.y * b2;
                let t = texture.sample(u, v);

                let vc = if flat_color {
                    c0
                } else {
                    let b2c = b2.max(0.0);
                    [
                        ((c0[0] as f32) * b0 + (c1[0] as f32) * b1 + (c2[0] as f32) * b2c + 0.5)
                            .clamp(0.0, 255.0) as u8,
                        ((c0[1] as f32) * b0 + (c1[1] as f32) * b1 + (c2[1] as f32) * b2c + 0.5)
                            .clamp(0.0, 255.0) as u8,
                        ((c0[2] as f32) * b0 + (c1[2] as f32) * b1 + (c2[2] as f32) * b2c + 0.5)
                            .clamp(0.0, 255.0) as u8,
                        ((c0[3] as f32) * b0 + (c1[3] as f32) * b1 + (c2[3] as f32) * b2c + 0.5)
                            .clamp(0.0, 255.0) as u8,
                    ]
                };

                let src = [
                    mul_u8(vc[0] as u32, t[0] as u32) as u8,
                    mul_u8(vc[1] as u32, t[1] as u32) as u8,
                    mul_u8(vc[2] as u32, t[2] as u32) as u8,
                    mul_u8(vc[3] as u32, t[3] as u32) as u8,
                ];
                blend_premultiplied(fb, (row_offset + (px as usize)) * 4, src);
            }
            w0 += step_x0;
            w1 += step_x1;
            w2 += step_x2;
        }
        row_w0 += step_y0;
        row_w1 += step_y1;
        row_w2 += step_y2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::Mesh;

    #[test]
    fn shared_diagonal_quad_has_zero_cracks_and_zero_double_blend() {
        let mut rast = SoftwareRasterizer::new();
        let semi = Color32::from_rgba_unmultiplied(200, 100, 50, 128);
        let mut mesh = Mesh::default();
        mesh.colored_vertex(Pos2::new(2.0, 2.0), semi);
        mesh.colored_vertex(Pos2::new(14.0, 2.0), semi);
        mesh.colored_vertex(Pos2::new(14.0, 14.0), semi);
        mesh.colored_vertex(Pos2::new(2.0, 14.0), semi);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);

        let prim = ClippedPrimitive {
            clip_rect: Rect::from_min_max(Pos2::ZERO, Pos2::new(16.0, 16.0)),
            primitive: Primitive::Mesh(mesh),
        };
        let fb = rast.render_frame(16, 16, Color32::from_rgb(20, 20, 20), &[prim], 1.0);

        let expected = {
            let mut px = [20u8, 20, 20, 255];
            blend_premultiplied(&mut px, 0, semi.to_array());
            px
        };

        for y in 2..14 {
            for x in 2..14 {
                let off = (y * 16 + x) * 4;
                assert_eq!(
                    &fb[off..off + 4],
                    &expected,
                    "pixel ({x}, {y}) cracked or double-blended along diagonal"
                );
            }
        }
    }

    #[test]
    fn full_tekksdr_ui_renders_cleanly_via_software_rasterizer() {
        crate::app::set_active_renderer_label("canvas2d");
        let ctx = egui::Context::default();
        let mut app = crate::TekkSdrApp::new_with_storage(&ctx, None);
        let mut rast = SoftwareRasterizer::new();

        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 720.0))),
            ..Default::default()
        };
        raw.max_texture_side = Some(SoftwareRasterizer::MAX_TEXTURE_SIDE);

        let mut last_primitives = Vec::new();
        let mut ppp = 1.0;
        for _ in 0..2 {
            let mut out = ctx.run_ui(raw.clone(), |ui| {
                app.step_logic(ui.ctx());
                app.show_ui(ui);
            });
            rast.apply_textures_delta(&mut out.textures_delta);
            ppp = out.pixels_per_point;
            last_primitives = ctx.tessellate(out.shapes, ppp);
        }

        let fb = rast.render_frame(
            1280,
            720,
            crate::theme::BG_CANVAS,
            &last_primitives,
            ppp,
        );
        assert_eq!(fb.len(), 1280 * 720 * 4);

        // Verify multiple distinct UI colors rendered (toolbar, VFO digits, sidebar, spectrum grid, waterfall)
        let mut distinct_colors = std::collections::HashSet::new();
        for px in fb.chunks_exact(4).step_by(37) {
            distinct_colors.insert([px[0], px[1], px[2]]);
        }
        assert!(
            distinct_colors.len() > 20,
            "expected rich SDR++ UI output, got only {} distinct colors",
            distinct_colors.len()
        );
    }

    #[test]
    fn mobile_portrait_and_landscape_viewports_never_panic_or_freeze() {
        crate::app::set_active_renderer_label("webgl");
        let viewports = [
            (360.0, 800.0), // Android portrait
            (390.0, 844.0), // iPhone portrait
            (412.0, 915.0), // Pixel / Galaxy portrait (used to trigger plot_rect < 144px clamp panic!)
            (430.0, 932.0), // Pro Max portrait
            (667.0, 375.0), // Compact mobile landscape
            (844.0, 390.0), // Modern mobile landscape
            (915.0, 412.0), // Large mobile landscape
            (260.0, 320.0), // Ultra-narrow stress test
        ];

        for (w, h) in viewports {
            let ctx = egui::Context::default();
            let mut app = crate::TekkSdrApp::new_with_storage(&ctx, None);
            // Populate dense bookmarks right around 100.1 MHz to exercise spectrum bookmark flags at every width
            app.apply_test_mobile_scenario(&ctx, true);

            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(w, h))),
                max_texture_side: Some(SoftwareRasterizer::MAX_TEXTURE_SIDE),
                ..Default::default()
            };

            // Pass 1: auto-collapsed mobile view; Pass 2: explicitly open sidebar drawer on mobile!
            for open_drawer in [false, true] {
                app.set_sidebar_open_for_test(open_drawer);
                let mut out = ctx.run_ui(raw.clone(), |ui| {
                    app.step_logic(ui.ctx());
                    app.show_ui(ui);
                });
                out.textures_delta.clear();
                let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
                assert!(!prims.is_empty(), "empty UI at viewport {w}x{h} (drawer={open_drawer})");
            }
        }
    }
}
