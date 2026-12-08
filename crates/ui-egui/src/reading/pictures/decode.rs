// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Pictures read, within limits (they are hostile input), into pixels or textures: whole, shrunk
//! to fit, or cut to a circle (a person's picture).

use super::*;

/// A picture cut to a circle: its middle square is kept (a picture that isn't square would
/// otherwise fill a square box stretched, its circle an oval), then everything outside the
/// circle goes, with a pixel of smoothing at its edge.
fn round_pixels(img: image::RgbaImage) -> ([usize; 2], Vec<u8>) {
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let square = if side == 0 || (w == side && h == side) {
        img
    } else {
        image::imageops::crop_imm(&img, (w - side) / 2, (h - side) / 2, side, side).to_image()
    };
    let (w, h) = (square.width() as f32, square.height() as f32);
    let mut ci = egui::ColorImage::from_rgba_unmultiplied([square.width() as usize, square.height() as usize], square.as_raw());
    let (cx, cy, r) = (w / 2.0, h / 2.0, w.min(h) / 2.0);
    for (i, px) in ci.pixels.iter_mut().enumerate() {
        let (x, y) = ((i % square.width() as usize) as f32 + 0.5, (i / square.width() as usize) as f32 + 0.5);
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        if d > r {
            px[3] = 0;
        } else if d > r - 1.0 {
            px[3] = (f32::from(px[3]) * (r - d)) as u8;
        }
    }
    let bytes = ci.pixels.iter().flat_map(|p| p.to_array()).collect();
    ([square.width() as usize, square.height() as usize], bytes)
}

/// A picture cut to a circle: what a person's picture looks like in a round avatar.
pub(crate) fn decode_round(ctx: &egui::Context, name: &str, data: &[u8], max: u32) -> Option<egui::TextureHandle> {
    decode_with(ctx, name, data, max, true)
}

/// The most bytes a picture's pixels may take once decoded, in [`decoded`].
const MAX_DECODED: u64 = 256 << 20;

/// A picture read, within limits: anything bigger than this is hostile, not a picture.
fn decoded(data: &[u8]) -> Option<image::DynamicImage> {
    decoded_within(data, MAX_DECODED)
}

/// [`decoded`], its pixels within `max_alloc` bytes.
fn decoded_within(data: &[u8], max_alloc: u64) -> Option<image::DynamicImage> {
    if data.len() > 30 << 20 {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(max_alloc);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    reader.limits(limits);
    oriented(reader, max_alloc)
}

/// A picture decoded within its reader's limits and turned the way up its camera says (a phone's
/// photo, EXIF's orientation): decoded as stored, a photo taken upright would show on its side.
/// One whose pixels would take more than `max_alloc` bytes is refused before they are allocated:
/// the reader's own `decode` checks that, but a decoder taken from it (to read the orientation)
/// leaves it to its caller, its `max_alloc` then bounding only its own buffers.
fn oriented<R: std::io::BufRead + std::io::Seek>(reader: image::ImageReader<R>, max_alloc: u64) -> Option<image::DynamicImage> {
    use image::ImageDecoder as _;
    let mut decoder = reader.into_decoder().ok()?;
    if decoder.total_bytes() > max_alloc {
        return None;
    }
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut decoded = image::DynamicImage::from_decoder(decoder).ok()?;
    decoded.apply_orientation(orientation);
    Some(decoded)
}

/// A picture from a stranger read within `max_pixels` pixels and `max_alloc` bytes: its header
/// says its size before anything is decoded, and one bigger is refused unread. Behind
/// `catch_unwind`: a picture that makes the decoder panic is no picture. Pure, so it runs off the
/// window's thread.
pub(crate) fn decode_bounded(data: &[u8], max_pixels: u64, max_alloc: u64) -> Option<image::DynamicImage> {
    std::panic::catch_unwind(|| {
        let reader = || image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok();
        let (w, h) = reader()?.into_dimensions().ok()?;
        if w == 0 || h == 0 || u64::from(w).saturating_mul(u64::from(h)) > max_pixels {
            return None;
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(w);
        limits.max_image_height = Some(h);
        limits.max_alloc = Some(max_alloc);
        let mut reader = reader()?;
        reader.limits(limits);
        oriented(reader, max_alloc)
    })
    .ok()
    .flatten()
}

/// A picture's pixels, whole (to copy it).
pub(crate) fn color_image(data: &[u8]) -> Option<egui::ColorImage> {
    let img = decoded(data)?.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

/// Pixels pasted (a screenshot) as a PNG, to go in a message.
pub(crate) fn png_of(img: &egui::ColorImage) -> Option<Vec<u8>> {
    let [w, h] = img.size;
    if w == 0 || h == 0 || w > 12_000 || h > 12_000 {
        return None;
    }
    let bytes: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let rgba = image::RgbaImage::from_raw(u32::try_from(w).ok()?, u32::try_from(h).ok()?, bytes)?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(rgba).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

pub(in crate::reading) fn decode_with(ctx: &egui::Context, name: &str, data: &[u8], max: u32, round: bool) -> Option<egui::TextureHandle> {
    decode_sized_with(ctx, name, data, max, round).map(|(tex, _)| tex)
}

/// [`attachments::decode`], with the picture's own size (in pixels, the texture's being smaller
/// when it was shrunk).
pub(crate) fn decode_sized(ctx: &egui::Context, name: &str, data: &[u8], max: u32) -> Option<(egui::TextureHandle, Vec2)> {
    decode_sized_with(ctx, name, data, max, false)
}

fn decode_sized_with(ctx: &egui::Context, name: &str, data: &[u8], max: u32, round: bool) -> Option<(egui::TextureHandle, Vec2)> {
    let limit = ctx.input(|i| i.max_texture_side).try_into().unwrap_or(u32::MAX);
    let (ci, filter, own) = pixels_of(data, max, limit, round)?;
    Some((ctx.load_texture(name, ci, filter), own))
}

/// A picture's pixels, at most `max` pixels on a side and never more than `limit` (the graphics
/// card's largest), how to draw them, and the picture's own size; pure, so it can run off the
/// window's thread (from upstream 321bef2). Pictures are hostile input: see [`decoded`].
pub(crate) fn decode_pixels(data: &[u8], max: u32, limit: u32) -> Option<(egui::ColorImage, egui::TextureOptions, Vec2)> {
    pixels_of(data, max, limit, false)
}

/// [`decode_pixels`], but behind `catch_unwind` and with the header's size checked before
/// anything is decoded ([`decode_bounded`]): for a picture read where a decoder's panic must
/// not reach the window's thread (a contact's picture, from a card or a file).
pub(crate) fn decode_pixels_bounded(data: &[u8], max: u32, limit: u32) -> Option<(egui::ColorImage, egui::TextureOptions, Vec2)> {
    // The input's own size is checked here: `decode_bounded` bounds the pixels, not the bytes.
    if data.len() > 30 << 20 {
        return None;
    }
    let decoded = decode_bounded(data, 12_000 * 12_000, MAX_DECODED)?;
    Some(pixels_of_decoded(decoded, max, limit, false))
}

fn pixels_of(data: &[u8], max: u32, limit: u32, round: bool) -> Option<(egui::ColorImage, egui::TextureOptions, Vec2)> {
    let decoded = decoded(data)?;
    Some(pixels_of_decoded(decoded, max, limit, round))
}

fn pixels_of_decoded(decoded: image::DynamicImage, max: u32, limit: u32, round: bool) -> (egui::ColorImage, egui::TextureOptions, Vec2) {
    let own = vec2(decoded.width() as f32, decoded.height() as f32);
    // Never bigger than the graphics card takes (a software or browser one may take 2048 only).
    let max = max.min(limit).max(1);
    // Shrink large pictures; never enlarge small ones (the painter scales them crisply).
    let img = if decoded.width() > max || decoded.height() > max { decoded.thumbnail(max, max) } else { decoded }.to_rgba8();
    let (size, pixels) = if round { round_pixels(img) } else { ([img.width() as usize, img.height() as usize], img.into_raw()) };
    let ci = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
    // Pixel art and tiny swatches stay crisp when scaled up.
    let filter = if size[0].max(size[1]) < 96 { egui::TextureOptions::NEAREST } else { egui::TextureOptions::LINEAR };
    (ci, filter, own)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4 by 2 JPEG whose camera says to turn it a quarter clockwise to see it (EXIF orientation
    /// 6, as a phone stores a photo taken upright): an EXIF block put in after the file's start.
    fn sideways_jpeg() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(4, 2, image::Rgb([200, 100, 50])).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        let jpeg = out.into_inner();
        // TIFF, little-endian: one entry, Orientation (0x0112), a SHORT of 6.
        let mut exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0".to_vec();
        exif.extend_from_slice(&[0x12, 0x01, 0x03, 0, 0x01, 0, 0, 0, 0x06, 0, 0, 0, 0, 0, 0, 0]);
        let len = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
        let mut file = jpeg[..2].to_vec();
        file.extend_from_slice(&[0xFF, 0xE1, len[0], len[1]]);
        file.extend_from_slice(&exif);
        file.extend_from_slice(&jpeg[2..]);
        file
    }

    /// A phone's photo, stored on its side with the way up said, shows upright in a message and in
    /// a conversation's picture.
    #[test]
    fn a_photo_stored_on_its_side_shows_upright() {
        let (image, _, own) = decode_pixels(&sideways_jpeg(), 512, 4096).unwrap();
        assert_eq!(image.size, [2, 4], "turned as its EXIF says, not as stored");
        assert_eq!(own, vec2(2.0, 4.0));
        let bounded = decode_bounded(&sideways_jpeg(), 512 * 4096, 256 << 20).unwrap();
        assert_eq!((bounded.width(), bounded.height()), (2, 4));
    }

    /// A plain picture of `w` by `h` pixels, as a PNG (four bytes a pixel once decoded).
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// A picture whose pixels take more than the bytes allowed is refused before they are
    /// allocated: a few hundred kilobytes of PNG can say 12,000 by 12,000 pixels, more than half
    /// a gigabyte once decoded. The check went when pictures came to be turned as their EXIF says.
    #[test]
    fn a_picture_bigger_once_decoded_than_allowed_is_refused() {
        // 100 by 100 by 4 bytes: 40,000 bytes of pixels.
        let picture = png(100, 100);
        assert!(decoded_within(&picture, 20_000).is_none(), "40,000 bytes of pixels, 20,000 allowed");
        assert!(decode_bounded(&picture, 1_000_000, 20_000).is_none(), "40,000 bytes of pixels, 20,000 allowed");
        // Within the bytes allowed, it is read.
        assert!(decoded_within(&picture, 40_000).is_some());
        assert!(decode_bounded(&picture, 1_000_000, 40_000).is_some());
        assert!(decode_pixels(&picture, 512, 4096).is_some());
    }

    /// A picture that isn't square is cut to its middle square before the circle: drawn in a
    /// square box, a wide one was stretched and its "circle" came out an oval.
    #[test]
    fn a_round_picture_keeps_its_middle_square() {
        let wide = image::RgbaImage::from_pixel(8, 4, image::Rgba([200, 100, 50, 255]));
        let (size, pixels) = round_pixels(wide);
        assert_eq!(size, [4, 4], "cut to the middle square, not stretched");
        assert_eq!(pixels.len(), 4 * 4 * 4, "one RGBA for each pixel of the square");
        let alpha = |i: usize| pixels[i * 4 + 3];
        assert_eq!((alpha(0), alpha(3)), (0, 0), "the corners fall outside the circle");
        assert!(alpha(5) > 0 || alpha(6) > 0, "the middle is kept");
        // A square picture is left as it is.
        let square = image::RgbaImage::from_pixel(16, 16, image::Rgba([1, 2, 3, 255]));
        assert_eq!(round_pixels(square).0, [16, 16]);
    }
}
