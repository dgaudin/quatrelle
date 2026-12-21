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
use crate::look::portraits::{self, Portrait};

/// The most pixels across a contact's picture is kept at: larger than it's ever shown, and small
/// enough for any server to keep in a card.
const SIDE: u32 = portraits::SIDE;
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

/// What a form's picture is decoded to for its header: its pixels.
pub(crate) type HeaderPixels = Option<egui::ColorImage>;

/// The header's picture being made on the pictures lane: the bytes it's made from (held, so it's
/// known by what it is), the work's answer, and its stop flag.
pub(crate) struct HeaderPhotoAsk {
    pub(crate) bytes: Arc<[u8]>,
    pub(crate) answer: std::sync::mpsc::Receiver<HeaderPixels>,
    pub(crate) cancelled: Arc<std::sync::atomic::AtomicBool>,
}

/// A header's picture made, kept in the context with the bytes it was made from: found by what
/// the picture is, never by where its bytes are (another card's may come to the same place). One
/// is kept for each picture the contact forms open show (several can be open, each in its
/// window), let go once none shows it.
#[derive(Clone)]
struct HeaderPhoto {
    bytes: Arc<[u8]>,
    picture: Option<Portrait>,
}

fn header_id() -> egui::Id {
    egui::Id::unique("contact-form-photo")
}

/// The header picture's pixels from a form's bytes: decoded within limits and behind
/// `catch_unwind` (a card's picture comes from its server, or a file from anyone), shrunk to
/// [`SIDE`]. Pure: it runs on the pictures lane, never in the window.
pub(crate) fn header_pixels(photo: &[u8], limit: u32) -> HeaderPixels {
    crate::reading::decode_pixels_bounded(photo, SIDE, limit).map(|(image, _, _)| image)
}

/// Whether the header's picture for `photo` is made already.
pub(crate) fn header_photo_made(ctx: &egui::Context, photo: &Arc<[u8]>) -> bool {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<HeaderPhoto>>(header_id()).iter().any(|h| h.bytes == *photo))
}

/// Keep `pixels` as the header's picture for `photo`, in place of one made before from the same.
pub(crate) fn keep_header_photo(ctx: &egui::Context, photo: Arc<[u8]>, pixels: HeaderPixels) {
    let picture = pixels.and_then(|image| Portrait::new("contact-form-photo", image));
    ctx.data_mut(|d| {
        let kept = d.get_temp_mut_or_default::<Vec<HeaderPhoto>>(header_id());
        kept.retain(|h| h.bytes != photo);
        kept.push(HeaderPhoto { bytes: photo, picture });
    });
}

/// The headers' pictures no form open shows let go (`wanted`: the ones they show): a form closed,
/// or its picture taken away.
pub(crate) fn keep_header_photos(ctx: &egui::Context, wanted: &[Arc<[u8]>]) {
    ctx.data_mut(|d| {
        if wanted.is_empty() {
            d.remove::<Vec<HeaderPhoto>>(header_id());
        } else {
            d.get_temp_mut_or_default::<Vec<HeaderPhoto>>(header_id()).retain(|h| wanted.contains(&h.bytes));
        }
    });
}

/// The header's picture for `photo` once it's made off the window's thread
/// (`MailApp::contact_header_photo`); `None` meanwhile (the initials show), or when there's none
/// or it can't be read.
pub(super) fn portrait(ui: &Ui, photo: Option<&Arc<[u8]>>) -> Option<Portrait> {
    let photo = photo?;
    ui.ctx()
        .data_mut(|d| d.get_temp_mut_or_default::<Vec<HeaderPhoto>>(header_id()).iter().find(|h| h.bytes == *photo).and_then(|h| h.picture.clone()))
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
