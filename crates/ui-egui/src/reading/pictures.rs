// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The pictures of a message: drawn where its HTML puts them, and copied or saved from their
//! menu. Those sent with it are taken out of it and decoded with its others ([`Pictures`]).

use super::*;
use crate::look::portraits::{self, Place};

mod cache;
mod decode;

pub(crate) use cache::{Got, OPENED_PX, Pictures, Want};
pub(crate) use decode::SMALL_DRAWING;
pub(super) use decode::decode_with;
pub(crate) use decode::{color_image, decode_bounded, decode_pixels, decode_pixels_bounded, png_of};

/// Draw one picture of an HTML message at the size the message sets (`size`), in `width`, `zoom`
/// times (wider than that when zoomed in); `false` when it can't be shown (yet), else with the
/// picture's response when it is drawn (a link around it is followed from that). Right-clicked, it
/// is copied — whole, not as shrunk to fit — or, one sent with the message, saved.
#[allow(clippy::too_many_arguments)]
pub(super) fn picture(
    s: &Session,
    st: &mut UiState,
    ui: &mut Ui,
    key: &MessageKey,
    p: &mime::Parsed,
    src: &str,
    allowed: bool,
    width: f32,
    size: Option<mime::ImageSize>,
    zoom: f32,
    acts: &mut Vec<Action>,
) -> (bool, Option<egui::Response>) {
    // Its room beside it comes out of the width it may take. Tracking pixels and spacers that set
    // no size: nothing to see.
    let (room, view, from) = (beside(size, width), ui.clip_rect(), ui.cursor().min);
    let shown = |own: Vec2| shown_size(own, size, room);
    let place = |own: Vec2| shown(own).map(|at| placed(view, Rect::from_min_size(from, at * zoom)));
    let (tex, own) = match picture_texture(s, st, ui.ctx(), key, p, src, allowed, zoom, place) {
        Pic::Ready(tex, own) => (Some(tex), own),
        Pic::Unseen(own) => (None, own),
        Pic::Loading => {
            ui.spinner();
            return (true, None);
        }
        Pic::Missing => return (false, None),
    };
    let Some(at) = shown(own) else { return (true, None) };
    let r = drawn(ui, tex.as_ref(), at * zoom, size, zoom);
    if r.secondary_clicked() {
        super::body::text_selection::take_right_click(ui.ctx());
    }
    r.context_menu(|ui| {
        if ui.button(tl!("Copy picture")).clicked() {
            if let Some(img) = picture_bytes(s, &st.pictures, key, p, src).and_then(|b| color_image(&b)) {
                ui.ctx().copy_image(img);
            }
            ui.close();
        }
        if let Some(index) = sent_with(p, src)
            && ui.button(tl!("Save picture as…")).clicked()
        {
            acts.push(Action::SaveAttachment(index));
            ui.close();
        }
    });
    (true, Some(r))
}

/// Where a picture drawn in `rect` goes, `view` being what's in sight: near it down to a window's
/// height over and under, so one scrolled to is there already.
fn placed(view: Rect, rect: Rect) -> Place {
    let more = view.height().max(0.0);
    let near = !more.is_finite() || (rect.top() <= view.bottom() + more && rect.bottom() >= view.top() - more);
    Place { at: rect.size(), near }
}

/// The attachment a picture sent with the message is (named by `cid:`, or by the name or
/// address it was sent under); `None` for one on the web.
fn sent_with(p: &mime::Parsed, src: &str) -> Option<usize> {
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return None;
    }
    mime::picture_attachment(p, src)
}

/// A picture's own bytes: as sent with the message (as taken out for it while that's kept), or as
/// downloaded from the web.
fn picture_bytes(s: &Session, pics: &Pictures, key: &MessageKey, p: &mime::Parsed, src: &str) -> Option<Vec<u8>> {
    if let Some(index) = sent_with(p, src) {
        if let Some(data) = pics.source(key, index) {
            return Some(data.to_vec());
        }
        let raw = s.kept_or_held(key)?;
        return mime::attachment_data(&raw, index);
    }
    match s.pictures.get(src) {
        Some(quatrelle_engine::Picture::Ready(bytes)) => Some(bytes.to_vec()),
        _ => None,
    }
}

/// The widest a picture in a message is shown, in points.
const WIDEST: f32 = 900.0;

/// How big a picture of its own size `own` shows in room `width` wide: at the size the message
/// sets (`size`: both sides as set, as Outlook and browsers stretch it; one side, the other keeping
/// its shape), else its own (a pixel a point, as Outlook shows one, at most [`WIDEST`]); no wider
/// than `max-width` or the room, its shape kept. `None` for a tracking pixel or spacer that sets
/// no size: nothing to see. (Every picture showed at its own size: a logo made twice as sharp as it
/// says came out twice as big, and what was laid out around it moved: upstream 1721d72.)
pub(crate) fn shown_size(own: Vec2, size: Option<mime::ImageSize>, width: f32) -> Option<Vec2> {
    use mime::layout::Width;
    let set = size.filter(|z| z.width.is_some() || z.height.is_some());
    if set.is_none() && own.x <= 3.0 && own.y <= 3.0 {
        return None;
    }
    let shape = own.y.max(1.0) / own.x.max(1.0);
    // A percentage is of a box the message laid out, often narrower than this pane: a height set
    // beside it was meant for that width, so the shape is kept, no wider than a picture on its
    // own (a logo came out across the window, flat). A spacer has no shape to keep.
    let share = own.x > 3.0 && own.y > 3.0 && matches!(set.and_then(|z| z.width), Some(Width::Percent(_)));
    let w = set.and_then(|z| z.width).map(|w| match w {
        Width::Px(px) => px as f32,
        Width::Percent(pc) => width * f32::from(pc) / 100.0,
    });
    let h = set.and_then(|z| z.height).map(|h| h as f32);
    let (mut w, mut h) = match (w, h) {
        (Some(w), Some(_)) if share => (w, w * shape),
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * shape),
        (None, Some(h)) => (h / shape, h),
        (None, None) => (own.x, own.y),
    };
    let room = if set.is_some() && !share { width } else { width.min(WIDEST) };
    let most = size.and_then(|z| z.max_width).map_or(f32::INFINITY, |m| m as f32).min(room);
    if w > most {
        h *= most / w;
        w = most;
    }
    (w >= 0.5 && h >= 0.5).then(|| egui::vec2(w, h.min(8000.0)))
}

/// The width a picture may take in `width`, less the room the message leaves beside it.
fn beside(size: Option<mime::ImageSize>, width: f32) -> f32 {
    let [_, right, _, left] = size.map_or([0; 4], |z| z.margin);
    (width - f32::from(right) - f32::from(left)).max(1.0)
}

/// A picture drawn `at` big (points, zoomed), as the message draws it (`size`): with the room it
/// leaves around it (`margin`, `zoom` times) and its corners as round as it says
/// (`border-radius`, [`corner`]); its room alone without `tex` (far from what's in sight). Its
/// response is the picture's alone, not its room's.
fn drawn(ui: &mut Ui, tex: Option<&egui::TextureHandle>, at: Vec2, size: Option<mime::ImageSize>, zoom: f32) -> egui::Response {
    let look = size.unwrap_or_default();
    let [top, right, bottom, left] = look.margin.map(|m| f32::from(m) * zoom);
    let (rect, r) = if look.margin == [0; 4] {
        ui.allocate_exact_size(at, Sense::click())
    } else {
        let (room, around) = ui.allocate_exact_size(at + vec2(left + right, top + bottom), Sense::hover());
        let rect = Rect::from_min_size(room.min + vec2(left, top), at);
        (rect, ui.interact(rect, around.id.with("picture"), Sense::click()))
    };
    if let Some(tex) = tex {
        egui::Image::new(tex).fit_to_exact_size(at).maintain_aspect_ratio(false).corner_radius(corner(look.radius, at, zoom)).paint_at(ui, rect);
    }
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tl!("Picture")));
    r
}

/// How round the corners of a picture `at` big are, in points: a share of its smaller side
/// (half of it, a circle: a forge's avatar), or pixels `zoom` times; never more than half its
/// smaller side, nor than egui rounds (255).
fn corner(radius: Option<mime::layout::Width>, at: Vec2, zoom: f32) -> egui::CornerRadius {
    use mime::layout::Width;
    let side = at.x.min(at.y).max(0.0);
    let r = match radius {
        Some(Width::Percent(p)) => side * f32::from(p.min(50)) / 100.0,
        Some(Width::Px(px)) => px as f32 * zoom,
        None => 0.0,
    };
    egui::CornerRadius::same(r.clamp(0.0, side / 2.0).min(255.0).round() as u8)
}

/// How a line holding pictures lines its pieces up across, as a browser does, by the first of
/// its pictures that says ([`mime::LineAlign`]): at the bottom, a picture on the text's
/// baseline (the words beside a taller one at its foot); in the middle (`vertical-align:
/// middle`, a flexbox row's `align-items: center`: a forge's avatar beside its words); or at
/// the top.
pub(super) fn line_align(line: &[mime::Span]) -> Align {
    let said = line.iter().filter(|sp| sp.image.is_some()).filter_map(|sp| sp.image_size).map(|z| z.align).find(|a| *a != mime::LineAlign::Baseline);
    match said {
        Some(mime::LineAlign::Middle) => Align::Center,
        Some(mime::LineAlign::Top) => Align::TOP,
        _ => Align::BOTTOM,
    }
}

/// How tall the first row of a line holding pictures is from its start, as a browser makes a
/// line as tall as its tallest piece: its first picture's height and room as the message sets
/// them (both sides set: it's that tall shown or not), `zoom` times, when the words before it fit
/// beside it in `width` (a label before its badge: its words at the badge's foot, or its middle,
/// rather than at the top of a row the badge made taller after them); none otherwise, the row
/// growing as its pieces come.
pub(super) fn first_row(ui: &Ui, line: &[mime::Span], width: f32, zoom: f32, faces: &std::collections::BTreeSet<String>) -> f32 {
    use mime::layout::Width;
    let Some(at) = line.iter().position(|sp| sp.image.is_some()) else { return 0.0 };
    let Some(z) = line.get(at).and_then(|sp| sp.image_size) else { return 0.0 };
    let (Some(Width::Px(w)), Some(h)) = (z.width, z.height) else { return 0.0 };
    let [top, right, bottom, left] = z.margin.map(f32::from);
    let (w, h) = (w as f32, (h as f32).min(8000.0));
    // As narrow as its `max-width` makes it, its shape kept.
    let shrink = z.max_width.map_or(1.0, |m| (m as f32 / w.max(1.0)).min(1.0));
    let before: f32 = line
        .iter()
        .take(at)
        .map(|sp| ui.fonts_mut(|f| f.layout_no_wrap(sp.text.clone(), span_font_in(sp, faces, zoom), Color32::WHITE).size().x))
        .sum();
    if before + (w * shrink + left + right) * zoom > width {
        return 0.0;
    }
    (h * shrink + top + bottom) * zoom
}

/// The room a picture the message sizes keeps when it isn't shown: its width as set (no wider
/// than its `max-width` or `width`), and its height when that's set too; `None` when no width is
/// set, or one too thin to see (a spacer).
pub(crate) fn kept_room(size: Option<mime::ImageSize>, width: f32) -> Option<(f32, Option<f32>)> {
    use mime::layout::Width;
    let z = size?;
    let w = match z.width? {
        Width::Px(px) => px as f32,
        Width::Percent(pc) => width * f32::from(pc) / 100.0,
    };
    let w = w.min(z.max_width.map_or(f32::INFINITY, |m| m as f32)).min(width);
    (w >= 0.5).then(|| (w, z.height.map(|h| (h as f32).min(8000.0))))
}

/// A picture that can't be shown (on the web and not allowed, or not to be had), `zoom` times:
/// its description in brackets, in the link's colour in a link; or, when that is wider than the
/// picture would be ([`kept_room`]: a signature's icon 13 pixels wide), the picture's room — as
/// tall as it is wide, at most a line, unless the message sets its height — filled with what's
/// behind it when that shows (the box of colour around an icon), else outlined, its description
/// written in it when it holds its words ([`written_in`]: a product's photo), else on hover only.
/// A description wider than its place went down a narrow column a few letters a line, and pushed
/// the lines beside it out of line. A spacer ([`mime::spacer_described`]), or a picture whose
/// description only names its file ([`mime::names_itself`]) and isn't held by its place (across,
/// and down to a line of text when the message sets its height), keeps that room (none when the
/// message sets no width) and draws nothing in it, no bubble either: `None`. `[spacer-FFFFFF]` was
/// written across a white gap, a column a few pixels wide was framed, and a rule 6 high pushed the
/// layout down by a line; a file's name that fits stays written (`[4321]`, a phone number). A
/// tracking picture without a description (`never`: never loaded, whatever is shown) is left out
/// so too: a white spacer whose address a pixel 0 wide shares wrote `[picture]` over and under a
/// signature's frame and framed its gaps, pictures shown. A picture in a link is never left out
/// so: it stays the link, said and clicked as before.
pub(super) fn unseen(t: &Tokens, ui: &mut Ui, sp: &mime::Span, width: f32, page: [u8; 3], zoom: f32, never: bool) -> Option<egui::Response> {
    let alt = if sp.text.trim().is_empty() { "picture" } else { sp.text.trim() };
    let text = format!("[{alt}]");
    let zoom = zoom.max(0.01);
    let line = ui.text_style_height(&egui::TextStyle::Body);
    let kept = kept_room(sp.image_size, width / zoom);
    let room = kept.map(|(w, h)| vec2(w * zoom, h.map_or((w * zoom).min(line), |h| h * zoom)));
    let font = egui::TextStyle::Body.resolve(ui.style());
    let wide = ui.fonts_mut(|f| f.layout_no_wrap(text.clone(), font, Color32::WHITE).size().x);
    // Its height counts when the message sets it: a line of text must fit.
    let low = kept.and_then(|(_, h)| h).is_some_and(|h| h * zoom < line);
    let crowded = room.is_some_and(|room| wide > room.x) || low;
    // Never in a link: a signature's icon (`linkedin` for `…/linkedin.png`) stays the link.
    let spacer = mime::spacer_described(&sp.text)
        || (never && sp.text.trim().is_empty())
        || (crowded && mime::names_itself(sp.image.as_deref().unwrap_or_default(), &sp.text));
    if spacer && sp.link.is_none() {
        if let Some(room) = room {
            ui.allocate_space(room);
        }
        return None;
    }
    Some(match room {
        Some(room) if wide > room.x => {
            let sense = if sp.link.is_some() { Sense::click() } else { Sense::hover() };
            let (rect, r) = ui.allocate_exact_size(room, sense);
            // Too thin to see (a spacer): its room alone.
            if rect.width() >= 3.0 && rect.height() >= 3.0 {
                match theme::box_color(sp.background, page, t) {
                    Some(c) => ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(c[0], c[1], c[2])),
                    None => ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside),
                };
            }
            let ink = theme::mail_colors_on(None, sp.background, page, t, t.faint).0;
            if let Some(g) = written_in(ui, alt, rect, line, ink) {
                ui.painter().with_clip_rect(rect.shrink(1.0)).galley(rect.min + vec2(WRITTEN_PAD, WRITTEN_PAD / 2.0), g, ink);
            }
            // In a link, said as the link it opens.
            let role = if sp.link.is_some() { egui::Role::Link } else { egui::Role::Image };
            r.widget_info(|| egui::WidgetInfo::labeled(role, true, alt));
            r.on_hover_text(alt)
        }
        // Inside a link, its place is the link's.
        _ => match &sp.link {
            Some(_) => ui.add(egui::Link::new(RichText::new(text).color(t.accent))),
            None => ui.add(egui::Label::new(RichText::new(text).color(t.faint)).selectable(false)),
        },
    })
}

/// Room left between a box and the description written in it, in points.
const WRITTEN_PAD: f32 = 4.0;
/// Characters of a description written in a box, at most.
const WRITTEN_MAX: usize = 300;

/// A picture's description written in its box (`rect`) when it isn't shown, as Outlook writes it
/// in a picture it hasn't loaded, wrapped at its words, as many lines as the box holds: when the
/// box is a line high (`line`) or more and its longest words fit across (a product's photo of
/// 280 pixels); `None` for a smaller box (a signature's icon, a social network's of 24), whose
/// description is only on hover, never cut into letters.
fn written_in(ui: &Ui, alt: &str, rect: Rect, line: f32, ink: Color32) -> Option<std::sync::Arc<egui::Galley>> {
    let across = rect.width() - 2.0 * WRITTEN_PAD;
    if rect.height() < line || across < line {
        return None;
    }
    let alt: String = alt.chars().take(WRITTEN_MAX).collect();
    let font = egui::TextStyle::Body.resolve(ui.style());
    // The longest few by letters, measured.
    let mut words: Vec<&str> = alt.split_whitespace().collect();
    words.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    let fits = words.iter().take(3).all(|w| ui.fonts_mut(|f| f.layout_no_wrap((*w).to_string(), font.clone(), ink).size().x) <= across);
    if !fits {
        return None;
    }
    let mut job = egui::text::LayoutJob::simple(alt, font, ink, across);
    job.wrap.max_rows = ((rect.height() - WRITTEN_PAD) / line).floor().max(1.0) as usize;
    Some(ui.fonts_mut(|f| f.layout_job(job)))
}

/// The most pixels on a side a picture is decoded at to be shown: no more than it can be shown
/// at on this screen, `zoom` times its size.
fn shown_pixels(ctx: &egui::Context, zoom: f32) -> u32 {
    (WIDEST * ctx.pixels_per_point() * zoom.max(1.0)).clamp(WIDEST, 4096.0) as u32
}

/// A message's picture, as far as it can be had now.
pub(super) enum Pic {
    /// Its texture, and its own size (the texture can be smaller).
    Ready(egui::TextureHandle, Vec2),
    /// Being downloaded.
    Loading,
    /// Far from what's in sight and not kept, or nothing of it to see: its own size.
    Unseen(Vec2),
    /// Not in the message, not allowed yet, or not a picture.
    Missing,
}

/// A picture of an HTML message: one inside it (`cid:`) always, one on the web once allowed;
/// made for where it goes (`place`, from its own size), `zoom` times its size at most. Those of
/// the web are decoded off the window's thread as the others are (each was in the frame that
/// first showed it).
#[allow(clippy::too_many_arguments)]
pub(super) fn picture_texture(
    s: &Session,
    st: &mut UiState,
    ctx: &egui::Context,
    key: &MessageKey,
    p: &mime::Parsed,
    src: &str,
    allowed: bool,
    zoom: f32,
    place: impl FnOnce(Vec2) -> Option<Place>,
) -> Pic {
    let most = shown_pixels(ctx, zoom);
    // One sent with the message: by `cid:`, or by the name or address it was sent under.
    // At the size it's shown at, not as an attachment's thumbnail (a screenshot was drawn 480
    // points wide).
    let lower = src.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        // Its message's text alone is here: the picture comes with the whole of it, or not at
        // all once that failed; nothing is kept meanwhile (its index can differ there).
        if s.text_first(key) {
            let failed = s.reading.iter().chain(&s.windows).any(|r| &r.key == key && r.error.is_some());
            return if failed { Pic::Missing } else { Pic::Loading };
        }
        let Some(index) = sent_with(p, src) else { return Pic::Missing };
        // Taken out with the message's others, in one read, and decoded a step at a time (each
        // read the whole message again, all in the frame that first showed it: upstream 321bef2).
        return st.pictures.fitting(ctx, key, index, Want::Body(most), place).into();
    }
    if !allowed {
        return Pic::Missing;
    }
    match s.pictures.get(src) {
        Some(quatrelle_engine::Picture::Ready(bytes)) => portraits::web(ctx, bytes, most, place).into(),
        Some(quatrelle_engine::Picture::Loading) => Pic::Loading,
        _ => Pic::Missing,
    }
}

impl From<Got> for Pic {
    fn from(got: Got) -> Pic {
        match got {
            Got::Ready(tex, own) => Pic::Ready(tex, own),
            Got::Pending => Pic::Loading,
            Got::Unseen(own) => Pic::Unseen(own),
            Got::Failed => Pic::Missing,
        }
    }
}

/// A picture carried with what's drawn (a signature's, by `cid:`), as a message's: at the size
/// its HTML sets (a signature's logo often does), else its own, up to `width`, `zoom` times.
pub(super) fn carried_picture(
    st: &mut UiState,
    ui: &mut Ui,
    pic: &mime::InlinePicture,
    width: f32,
    size: Option<mime::ImageSize>,
    zoom: f32,
) -> Option<egui::Response> {
    let (room, view, from) = (beside(size, width), ui.clip_rect(), ui.cursor().min);
    let shown = |own: Vec2| shown_size(own, size, room);
    let place = |own: Vec2| shown(own).map(|at| placed(view, Rect::from_min_size(from, at * zoom)));
    let (tex, own) = match portraits::carried(ui.ctx(), &pic.data, shown_pixels(ui.ctx(), zoom), place) {
        Got::Ready(tex, own) => (Some(tex), own),
        Got::Unseen(own) => (None, own),
        Got::Pending => {
            ui.spinner();
            return None;
        }
        Got::Failed => {
            ui.label(RichText::new(format!("[{}]", pic.name)).color(st.tokens.faint));
            return None;
        }
    };
    let at = shown(own)?;
    let r = drawn(ui, tex.as_ref(), at * zoom, size, zoom);
    Some(if pic.name.trim().is_empty() { r } else { r.accessible_name(pic.name.as_str()) })
}

/// Where a picture of its own size `own` covering `rect` goes: as big as it takes to cover it.
pub(super) fn covering(ui: &Ui, own: Vec2, rect: Rect) -> Option<Place> {
    let by = (rect.width() / own.x.max(1.0)).max(rect.height() / own.y.max(1.0));
    (own.x >= 1.0 && own.y >= 1.0 && by.is_finite() && by > 0.0).then(|| Place { at: own * by, ..placed(ui.clip_rect(), rect) })
}

/// A picture covering `rect`, cropped to keep its shape (CSS's `background-size: cover`).
pub(super) fn cover(tex: &egui::TextureHandle, rect: egui::Rect) -> egui::Shape {
    let sz = tex.size_vec2();
    if sz.x < 1.0 || sz.y < 1.0 || rect.width() < 1.0 || rect.height() < 1.0 {
        return egui::Shape::Noop;
    }
    let scale = (rect.width() / sz.x).max(rect.height() / sz.y);
    let part = vec2((rect.width() / (sz.x * scale)).min(1.0), (rect.height() / (sz.y * scale)).min(1.0));
    let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), part);
    egui::Shape::image(tex.id(), rect, uv, Color32::WHITE)
}

#[cfg(test)]
mod tests {
    use super::decode::decode_sized;
    use super::*;

    #[test]
    fn a_picture_shows_at_its_own_size_up_to_the_width() {
        // A screenshot wider than the reading pane fills it, its shape kept (it was drawn as its
        // 480-pixel thumbnail); a small one keeps its size.
        assert_eq!(shown_size(vec2(1920.0, 1080.0), None, 640.0), Some(vec2(640.0, 360.0)));
        assert_eq!(shown_size(vec2(1920.0, 1080.0), None, 2000.0), Some(vec2(900.0, 506.25)));
        assert_eq!(shown_size(vec2(300.0, 200.0), None, 640.0), Some(vec2(300.0, 200.0)));
        // Decoded smaller than it is, it keeps its own size.
        let ctx = egui::Context::default();
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(2000, 1000))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (tex, own) = decode_sized(&ctx, "big", &png, shown_pixels(&ctx, 1.0)).unwrap();
        assert_eq!(own, vec2(2000.0, 1000.0));
        assert_eq!(tex.size(), [900, 450]);
    }

    #[test]
    fn a_picture_not_shown_keeps_the_width_it_sets() {
        use mime::layout::Width;
        let size = |width, height, max_width| Some(mime::ImageSize { width, height, max_width, ..Default::default() });
        // A signature's icon: 13 wide, its height left to the line.
        assert_eq!(kept_room(size(Some(Width::Px(13)), None, None), 640.0), Some((13.0, None)));
        assert_eq!(kept_room(size(Some(Width::Px(24)), Some(24), None), 640.0), Some((24.0, Some(24.0))));
        // No wider than its max-width or the room; a share of the room.
        assert_eq!(kept_room(size(Some(Width::Px(900)), Some(90), Some(600)), 640.0), Some((600.0, Some(90.0))));
        assert_eq!(kept_room(size(Some(Width::Px(900)), None, None), 300.0), Some((300.0, None)));
        assert_eq!(kept_room(size(Some(Width::Percent(50)), None, None), 300.0), Some((150.0, None)));
        // No width set (or none to see): nothing kept, its description shows.
        assert_eq!(kept_room(size(None, Some(20), None), 640.0), None);
        assert_eq!(kept_room(size(Some(Width::Px(0)), Some(1), None), 640.0), None);
        assert_eq!(kept_room(None, 640.0), None);
        // A height out of reason is capped.
        assert_eq!(kept_room(size(Some(Width::Px(10)), Some(u32::MAX), None), 640.0), Some((10.0, Some(8000.0))));
    }
}
