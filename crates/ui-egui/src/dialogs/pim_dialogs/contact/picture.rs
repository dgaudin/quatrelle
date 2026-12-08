// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A contact's picture (upstream issue #307): shown in the form's header in the initials'
//! place, chosen from a file, changed or taken away. A file chosen is shrunk to what a card
//! keeps (at most 256 pixels across, as JPEG, or PNG when it has see-through parts), so a
//! server takes it in the card and every client shows it.

use std::sync::Arc;

use image::ImageEncoder as _;

use super::*;

/// The most pixels across a contact's picture is kept at: larger than it's ever shown, and small
/// enough for any server to keep in a card.
const SIDE: u32 = 256;
/// The largest picture a card is given (as `contact.update` takes one).
const MAX_BYTES: usize = 512 * 1024;

/// A picture file as a contact's picture: turned the way its camera says (the decode reads the
/// EXIF orientation), shrunk and written again; `None` when it isn't a picture Quatrelle reads.
/// Pure, so it runs off the window's thread: the decode is bounded and behind `catch_unwind`
/// ([`crate::reading::decode_bounded`]), and the input's own size is checked here.
pub(crate) fn picture_for_contact(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > 30 << 20 {
        return None;
    }
    let img = crate::reading::decode_bounded(data, 12_000 * 12_000, 256 << 20)?;
    let img = if img.width() > SIDE || img.height() > SIDE { img.thumbnail(SIDE, SIDE) } else { img };
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let (pixels, _) = rgba.as_raw().as_chunks::<4>();
    let see_through = pixels.iter().any(|[_, _, _, a]| *a < 255);
    let mut out = Vec::new();
    if see_through {
        image::codecs::png::PngEncoder::new(&mut out).write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8).ok()?;
    } else {
        let rgb: Vec<u8> = pixels.iter().flat_map(|[r, g, b, _]| [*r, *g, *b]).collect();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).write_image(&rgb, w, h, image::ExtendedColorType::Rgb8).ok()?;
    }
    (!out.is_empty() && out.len() <= MAX_BYTES).then_some(out)
}

/// A picture as `contact.update` takes it: a `data:` URI of its kind.
pub(super) fn data_uri(data: &[u8]) -> String {
    let kind = if data.starts_with(b"\x89PNG") {
        "png"
    } else if data.starts_with(b"GIF8") {
        "gif"
    } else if data.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        "jpeg"
    };
    format!("data:image/{kind};base64,{}", quatrelle_engine::model::vcard::base64_encode(data))
}

/// The picture as one to draw, made once for the bytes it's given; `None` when there's none, or
/// it can't be read.
pub(super) fn texture(ui: &Ui, photo: Option<&Arc<[u8]>>) -> Option<egui::TextureHandle> {
    let photo = photo?;
    let id = egui::Id::unique(("contact-form-photo", (Arc::as_ptr(photo) as *const u8) as usize, photo.len()));
    if let Some(t) = ui.ctx().data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return t;
    }
    let limit = ui.ctx().input(|i| i.max_texture_side).try_into().unwrap_or(u32::MAX);
    // Bounded and behind `catch_unwind`: a card's picture may come from a server.
    let tex = crate::reading::decode_pixels_bounded(photo, SIDE, limit)
        .map(|(image, options, _)| ui.ctx().load_texture("contact-form-photo", image, options));
    ui.ctx().data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// The row that adds the picture, or changes or takes away the one there is.
pub(super) fn row(ui: &mut Ui, t: &Tokens, f: &mut ContactForm, acts: &mut Vec<Action>) {
    form_row(ui, t, false, None, "Picture", |ui| {
        let had = f.photo.is_some();
        if widgets::small_button(ui, Icon::Image, if had { "Change picture…" } else { "Add picture…" }, t, true).clicked() {
            acts.push(Action::ContactPicture);
        }
        if had && widgets::small_button(ui, Icon::Image, "Remove picture", t, true).clicked() {
            f.photo = None;
            f.photo_changed = true;
        }
    });
}
