// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a frame looks like, in pixels, without a graphics card: egui's own triangles filled as
//! the renderer fills them (colours and coverage blended as they are, textures read by their
//! nearest or linear filter, no smaller copies of a texture kept: `egui-wgpu` makes none).

use std::collections::HashMap;

use super::*;

/// The textures a context made, kept from frame to frame, and the window they're drawn in.
pub(in crate::tests) struct Screen {
    textures: HashMap<egui::TextureId, (egui::ColorImage, egui::TextureOptions)>,
    size: egui::Vec2,
    scale: f32,
}

impl Screen {
    /// A window of `size` points on a screen at `scale` pixels a point.
    pub(in crate::tests) fn new(size: egui::Vec2, scale: f32) -> Screen {
        Screen { textures: HashMap::new(), size, scale }
    }

    /// One frame of `draw`, and its triangles, their textures kept.
    pub(in crate::tests) fn frame(&mut self, ctx: &egui::Context, draw: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        let mut out = ctx.run_ui(input, draw);
        for (id, delta) in out.textures_delta.set.iter().flat_map(|(id, parts)| parts.iter().map(move |d| (id, d))) {
            let egui::ImageData::Color(image) = &delta.image;
            match delta.pos {
                None => {
                    self.textures.insert(*id, ((**image).clone(), delta.options));
                }
                Some([x0, y0]) => {
                    let (whole, _) = self.textures.get_mut(id).expect("a part of a texture there is");
                    for y in 0..image.size[1] {
                        for x in 0..image.size[0] {
                            let at = (y0 + y) * whole.size[0] + x0 + x;
                            whole.pixels[at] = image.pixels[y * image.size[0] + x];
                        }
                    }
                }
            }
        }
        out.textures_delta.clear();
        out
    }

    /// The part `of` (points) of what a frame drew, over white.
    pub(in crate::tests) fn pixels(&self, ctx: &egui::Context, out: egui::FullOutput, of: Rect) -> image::RgbaImage {
        let k = self.scale;
        let (x0, y0) = ((of.min.x * k).round() as i32, (of.min.y * k).round() as i32);
        let (w, h) = ((of.width() * k).round() as u32, (of.height() * k).round() as u32);
        let mut to = vec![[255.0f32; 3]; (w * h) as usize];
        for part in ctx.tessellate(out.shapes, out.pixels_per_point) {
            let egui::epaint::Primitive::Mesh(mesh) = &part.primitive else { continue };
            let Some((texture, options)) = self.textures.get(&mesh.texture_id) else { continue };
            let clip = part.clip_rect;
            for t in mesh.indices.as_chunks::<3>().0 {
                let v = [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]);
                let p = v.map(|v| (v.pos.x * k - x0 as f32, v.pos.y * k - y0 as f32));
                let edge = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
                let area = edge(p[0], p[1], p[2]);
                if area == 0.0 {
                    continue;
                }
                // Whether an edge's own pixels are this triangle's (the one beside it leaves them).
                let owns = |a: (f32, f32), b: (f32, f32)| {
                    let (dx, dy) = ((b.0 - a.0) * area.signum(), (b.1 - a.1) * area.signum());
                    dy < 0.0 || (dy == 0.0 && dx > 0.0)
                };
                // How many texels a pixel steps over: one or more is a reduction.
                let texels = {
                    let uv = |i: usize| (v[i].uv.x * texture.size[0] as f32, v[i].uv.y * texture.size[1] as f32);
                    let (a, b, c) = (uv(0), uv(1), uv(2));
                    (edge(a, b, c) / area).abs().sqrt()
                };
                let filter = if texels > 1.0 { options.minification } else { options.magnification };
                let low = |f: fn(&(f32, f32)) -> f32| p.iter().map(f).fold(f32::MAX, f32::min).floor().max(0.0) as u32;
                let high = |f: fn(&(f32, f32)) -> f32, most: u32| (p.iter().map(f).fold(f32::MIN, f32::max).ceil().max(0.0) as u32).min(most);
                for y in low(|p| p.1)..high(|p| p.1, h) {
                    for x in low(|p| p.0)..high(|p| p.0, w) {
                        let c = (x as f32 + 0.5, y as f32 + 0.5);
                        let at = egui::pos2((c.0 + x0 as f32) / k, (c.1 + y0 as f32) / k);
                        if !clip.contains(at) {
                            continue;
                        }
                        let e = [(p[1], p[2]), (p[2], p[0]), (p[0], p[1])].map(|(a, b)| (edge(a, b, c) / area, owns(a, b)));
                        if e.iter().any(|(w, own)| *w < 0.0 || (*w == 0.0 && !own)) {
                            continue;
                        }
                        let mix = |f: &dyn Fn(&egui::epaint::Vertex) -> f32| (0..3).map(|i| e[i].0 * f(&v[i])).sum::<f32>();
                        let texel = sample(texture, filter, mix(&|v| v.uv.x), mix(&|v| v.uv.y));
                        let src: [f32; 4] = std::array::from_fn(|i| mix(&|v| f32::from(v.color[i])) * texel[i] / 255.0);
                        let dst = &mut to[(y * w + x) as usize];
                        for i in 0..3 {
                            dst[i] = src[i] + dst[i] * (1.0 - src[3] / 255.0);
                        }
                    }
                }
            }
        }
        image::RgbaImage::from_fn(w, h, |x, y| {
            let [r, g, b] = to[(y * w + x) as usize].map(|v| v.round().clamp(0.0, 255.0) as u8);
            image::Rgba([r, g, b, 255])
        })
    }
}

/// A texture's colour at `u`, `v`, by its filter, its edges going on past it.
fn sample(t: &egui::ColorImage, filter: egui::TextureFilter, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (t.size[0] as i64, t.size[1] as i64);
    let get = |x: i64, y: i64| t.pixels[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize].to_array().map(f32::from);
    let (x, y) = (u * w as f32, v * h as f32);
    if filter == egui::TextureFilter::Nearest {
        return get(x.floor() as i64, y.floor() as i64);
    }
    let (x, y) = (x - 0.5, y - 0.5);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (x, y) = (x.floor() as i64, y.floor() as i64);
    let (a, b, c, d) = (get(x, y), get(x + 1, y), get(x, y + 1), get(x + 1, y + 1));
    std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
}

/// A picture `w` by `h`, each pixel as `f` says, as a PNG.
pub(in crate::tests) fn png_from(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(w, h, |x, y| image::Rgb(f(x, y))).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A picture `w` by `h` of black and white squares of `side` pixels: grey from afar.
pub(in crate::tests) fn fine(w: u32, h: u32, side: u32) -> Vec<u8> {
    png_from(w, h, |x, y| if (x / side + y / side).is_multiple_of(2) { [255; 3] } else { [0; 3] })
}

/// Where the pictures are in what a frame drew (all with a texture that isn't the fonts').
pub(in crate::tests) fn pictures_in(out: &egui::FullOutput) -> Vec<Rect> {
    fn walk(s: &Shape, found: &mut Vec<Rect>) {
        let (r, tex) = match s {
            Shape::Vec(v) => return v.iter().for_each(|s| walk(s, found)),
            Shape::Mesh(m) => (m.calc_bounds(), m.texture_id),
            Shape::Rect(r) => (r.rect, r.fill_texture_id()),
            _ => return,
        };
        if tex != egui::TextureId::default() {
            found.push(r);
        }
    }
    let mut found = Vec::new();
    out.shapes.iter().for_each(|c| walk(&c.shape, &mut found));
    found
}

/// The picture drawn about `w` by `h` points.
pub(in crate::tests) fn picture_of(out: &egui::FullOutput, w: f32, h: f32) -> Rect {
    let all = pictures_in(out);
    let found = all.iter().find(|r| (r.width() - w).abs() < 2.0 && (r.height() - h).abs() < 2.0);
    *found.unwrap_or_else(|| panic!("no picture of {w} by {h}: {all:?}"))
}

/// Fails on grain in what the screen shows of a picture that is an even grey from afar.
pub(in crate::tests) fn assert_smooth(what: &str, shown: &image::RgbaImage) {
    let all: Vec<f32> = shown.pixels().map(|p| f32::from(p.0[1])).collect();
    assert!(all.len() > 100, "{what}: hardly anything shown");
    let mean = all.iter().sum::<f32>() / all.len() as f32;
    let spread = (all.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / all.len() as f32).sqrt();
    eprintln!("{what}: mean {mean:.1}, spread {spread:.1}");
    assert!((mean - 127.5).abs() < 12.0 && spread < 16.0, "grain, {what}: mean {mean:.1}, spread {spread:.1}");
}

/// A scene with fine detail (branches, a fence, tiles) to look at, `w` by `h`.
pub(in crate::tests) fn scene(w: u32, h: u32) -> Vec<u8> {
    png_from(w, h, |px, py| {
        let (x, y) = (px as f32 / w as f32, py as f32 / h as f32);
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) as u8);
        let sun = ((x - 0.78).powi(2) + (y - 0.2).powi(2)).sqrt();
        if y > 0.72 {
            // Boards going away.
            let board = ((x - 0.5) / (y - 0.6) * 9.0).rem_euclid(1.0);
            return if board < 0.12 { [70, 46, 34] } else { mix([176.0, 130.0, 92.0], [214.0, 172.0, 126.0], y) };
        }
        if y > 0.52 && (x * 60.0).rem_euclid(1.0) < 0.4 {
            return [246, 244, 238];
        }
        if (x - 0.25).abs() < 0.2 && y > 0.18 && ((x * 38.0 + y * 21.0).sin() * (y * 47.0 - x * 19.0).sin()).abs() < 0.12 {
            return [44, 36, 32];
        }
        if sun < 0.09 { [255, 236, 170] } else { mix([112.0, 164.0, 214.0], [232.0, 214.0, 196.0], y * 1.6) }
    })
}

/// Pictures saved in one, one under the other, to look at.
pub(in crate::tests) fn save_under_each_other(all: &[image::RgbaImage], path: &std::path::Path) {
    let (w, h) = (all.iter().map(|s| s.width()).max().unwrap(), all.iter().map(|s| s.height() + 8).sum());
    let mut out = image::RgbaImage::from_pixel(w, h, image::Rgba([255; 4]));
    let mut y = 0i64;
    for s in all {
        image::imageops::replace(&mut out, s, 0, y);
        y += i64::from(s.height()) + 8;
    }
    out.save_with_format(path, image::ImageFormat::Png).unwrap();
}
