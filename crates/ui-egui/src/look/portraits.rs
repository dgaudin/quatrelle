// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People's pictures, drawn smoothly at any size and on any screen: each is shrunk to the very
//! pixels it covers there (a graphics card reading a picture of 240 pixels in a round of 44 looks
//! at a few of them only and skips the rest: grain), and its round edge is drawn on the screen by
//! egui, softened over a pixel, never cut in the picture.
//!
//! What is hostile here: the pictures (a card's or a directory's bytes, a sender's web picture).
//! They're decoded within limits and behind `catch_unwind`
//! ([`crate::reading::decode_pixels_bounded`]) on the pictures lane, off the window's thread, and
//! kept by what they are, never by whose they're said to be. How much: [`OUT`] with the lane at
//! once, [`HELD`] bytes and [`ENTRIES`] pictures kept (those on screen always are), and
//! [`SIZES`] sizes of each. Where there's no lane (the browser, the tests), [`INLINE`] a frame are
//! made in the window. Only a picture already small (at most [`SIDE`] pixels on a side, a
//! conversation's thumbnail's 480) is shrunk again while drawing, when it's shown at another size.
//!
//! The pictures of a message, from the web ([`web`]) or carried with what's drawn ([`carried`]),
//! are made the same way, at about the pixels they cover ([`sized`]): first at most [`FIRST`] on
//! a side, which says how big each is, then the size it's drawn at, the first one let go. Those
//! far from what's in sight keep their room only ([`Place`]).

use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use egui::emath::GuiRounding as _;
use egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Ui, vec2};
use quatrelle_engine::model::vcard::{MAX_PHOTO, Photo, base64_decode};

use crate::reading::Got;
use crate::services::{Lane, Services, Work};

/// The most pixels on a side a person's picture is kept at: enough for the largest shown (72
/// points) on a screen at three times.
pub(crate) const SIDE: u32 = 256;
/// The most sizes of a person's picture kept as textures (the least recently drawn goes).
const SIZES: usize = 6;
/// The most pictures with the lane at once, and made in a frame where there's none.
const OUT: usize = 16;
const INLINE: usize = 2;
/// The most pixels on a side a message's picture is first made at, before its own size is known.
const FIRST: u32 = 1024;
/// The most bytes of pictures kept, and the most pictures (one that can't be read counts too).
const HELD: usize = 64 << 20;
const ENTRIES: usize = 2_000;

/// How a person's picture is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cut {
    /// The middle square of it, in a round.
    Round,
    /// The whole of it, its shape kept.
    Whole,
}

/// A lock that outlives a panic elsewhere (what it guards is whole between steps).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A size of a picture as pixels: how it's cut, how big, and its texture.
type Size = (Cut, [u32; 2], TextureHandle);

/// A person's picture, and a texture of it for each size it's drawn at.
#[derive(Clone)]
pub(crate) struct Portrait(Arc<Kept>);

struct Kept {
    /// Its textures' name.
    name: &'static str,
    image: ColorImage,
    options: TextureOptions,
    sizes: Mutex<Vec<Size>>,
}

impl Portrait {
    /// A picture decoded already (off the window's thread), at most [`SIDE`] on a side; `None`
    /// for an empty one.
    pub(crate) fn new(name: &'static str, image: ColorImage) -> Option<Portrait> {
        Portrait::drawing(name, image, TextureOptions::LINEAR)
    }

    /// The same, drawn as `options` say when it's enlarged (a small drawing stays crisp).
    pub(crate) fn drawing(name: &'static str, image: ColorImage, options: TextureOptions) -> Option<Portrait> {
        (image.size[0] > 0 && image.size[1] > 0).then(|| Portrait(Arc::new(Kept { name, image, options, sizes: Mutex::default() })))
    }

    /// Its size in pixels, as it's kept.
    pub(crate) fn size(&self) -> egui::Vec2 {
        let [w, h] = self.0.image.size;
        vec2(w as f32, h as f32)
    }

    /// Drawn whole in `rect` (its shape and size as its owner sets them), on whole pixels, its
    /// corners `corner` round.
    pub(crate) fn framed(&self, ui: &Ui, rect: Rect, corner: f32) {
        let scale = ui.pixels_per_point();
        let to = [rect.width(), rect.height()].map(|v| pixels(v, scale));
        let rect = Rect::from_min_size(rect.min.round_to_pixels(scale), vec2(to[0] as f32, to[1] as f32) / scale);
        let tex = self.texture(ui.ctx(), Cut::Whole, to);
        egui::Image::new((tex.id(), rect.size())).corner_radius(corner).paint_at(ui, rect);
    }

    /// Its texture for `to` pixels, whole, made already (off the window's thread): `image`.
    pub(crate) fn ready_at(&self, ctx: &egui::Context, to: [u32; 2], image: ColorImage) {
        let _ = self.add(ctx, &mut lock(&self.0.sizes), Cut::Whole, to, image);
    }

    /// Drawn in a round of `radius` about `center`: the middle of a picture that isn't square.
    pub(crate) fn round(&self, ui: &Ui, center: Pos2, radius: f32) {
        let scale = ui.pixels_per_point();
        let px = pixels(radius * 2.0, scale);
        let side = px as f32 / scale;
        // On whole pixels, so the picture's fall on the screen's.
        let rect = Rect::from_min_size((center - vec2(radius, radius)).round_to_pixels(scale), vec2(side, side));
        let tex = self.texture(ui.ctx(), Cut::Round, [px, px]);
        // (egui rounds no more than half a side: a circle.)
        egui::Image::new((tex.id(), rect.size())).corner_radius((side / 2.0).ceil()).paint_at(ui, rect);
    }

    /// Drawn whole in `room`, as big as fits, in its middle.
    pub(crate) fn whole(&self, ui: &Ui, room: Rect) {
        let scale = ui.pixels_per_point();
        let to = whole_size(&self.0.image, [room.width(), room.height()].map(|v| pixels(v, scale)));
        let size = vec2(to[0] as f32, to[1] as f32) / scale;
        let rect = Rect::from_min_size((room.center() - size / 2.0).round_to_pixels(scale), size);
        let tex = self.texture(ui.ctx(), Cut::Whole, to);
        egui::Image::new((tex.id(), rect.size())).paint_at(ui, rect);
    }

    /// Its texture for `to` pixels, made the first time it's drawn that big.
    fn texture(&self, ctx: &egui::Context, cut: Cut, to: [u32; 2]) -> TextureHandle {
        let mut sizes = lock(&self.0.sizes);
        if let Some(i) = sizes.iter().position(|(c, s, _)| *c == cut && *s == to) {
            let found = sizes.remove(i);
            let tex = found.2.clone();
            sizes.push(found);
            return tex;
        }
        self.add(ctx, &mut sizes, cut, to, shrunk(&self.0.image, cut, to))
    }

    fn add(&self, ctx: &egui::Context, sizes: &mut Vec<Size>, cut: Cut, to: [u32; 2], image: ColorImage) -> TextureHandle {
        while sizes.len() >= SIZES {
            drop(sizes.remove(0));
        }
        let tex = ctx.load_texture(self.0.name, image, self.0.options);
        sizes.push((cut, to, tex.clone()));
        tex
    }
}

/// `points` in whole pixels, one at least (no more than any screen has).
fn pixels(points: f32, scale: f32) -> u32 {
    (points * scale).round().clamp(1.0, 4096.0) as u32
}

/// The pixels a whole picture takes in `room`, its shape kept.
fn whole_size(image: &ColorImage, room: [u32; 2]) -> [u32; 2] {
    let [w, h] = image.size.map(|v| v.max(1) as f32);
    let by = (room[0] as f32 / w).min(room[1] as f32 / h);
    [w, h].map(|v| (v * by).round().max(1.0) as u32)
}

/// `image` (its middle square for a round) shrunk to `to` pixels by a smooth filter that weighs
/// every pixel. One smaller than that stays as it is: the screen enlarges it smoothly.
fn shrunk(image: &ColorImage, cut: Cut, to: [u32; 2]) -> ColorImage {
    let [w, h] = image.size.map(|v| u32::try_from(v).unwrap_or(0));
    // Weighed as they are kept (their colours already times their opacity): what's see-through
    // doesn't bleed its hidden colour into the edges.
    let bytes = image.pixels.iter().flat_map(|p| p.to_array()).collect();
    let Some(pixels) = image::RgbaImage::from_raw(w, h, bytes) else { return image.clone() };
    let (x, y, w, h) = match cut {
        Cut::Round => (w.saturating_sub(h) / 2, h.saturating_sub(w) / 2, w.min(h), w.min(h)),
        Cut::Whole => (0, 0, w, h),
    };
    let part = image::imageops::crop_imm(&pixels, x, y, w, h);
    let to = [to[0].clamp(1, w.max(1)), to[1].clamp(1, h.max(1))];
    let small = if to == [w, h] { part.to_image() } else { image::imageops::resize(&*part, to[0], to[1], image::imageops::FilterType::CatmullRom) };
    let colours = small
        .pixels()
        // The filter can go a little past what it weighs: a colour is never more than its opacity.
        .map(|image::Rgba([r, g, b, a])| Color32::from_rgba_premultiplied(*r.min(a), *g.min(a), *b.min(a), *a))
        .collect();
    ColorImage::new([small.width() as usize, small.height() as usize], colours)
}

/// `image` shrunk to at most `px` pixels on a side as a person's is: a message's picture, a PDF's
/// page for its chip.
pub(crate) fn within_side(image: ColorImage, px: u32) -> ColorImage {
    if image.size.iter().all(|v| *v <= px as usize) {
        return image;
    }
    shrunk(&image, Cut::Whole, whole_size(&image, [px, px]))
}

/// `image` shrunk whole to exactly `to` pixels (no more than it has), for [`Portrait::ready_at`].
pub(crate) fn shrunk_to(image: &ColorImage, to: [u32; 2]) -> ColorImage {
    shrunk(image, Cut::Whole, to)
}

/// Where a texture made to fit `room` goes: in its middle, on the screen's whole pixels, a pixel
/// for each of its own when it was made for them (else as big as fits).
pub(crate) fn seated(tex: [usize; 2], room: Rect, scale: f32) -> Rect {
    let px = vec2(tex[0].max(1) as f32, tex[1].max(1) as f32);
    let by = (room.width() / px.x).min(room.height() / px.y);
    let size = if (by * scale - 1.0).abs() * px.max_elem() < 1.0 { px / scale } else { px * by };
    Rect::from_min_size((room.center() - size / 2.0).round_to_pixels(scale), size)
}

/// A picture's bytes as whoever shows it has them.
#[derive(Clone, Copy)]
enum Given<'a> {
    /// A card's, in base64.
    Text(&'a str),
    /// A picture from the web, as the session keeps it.
    Web(&'a Arc<Vec<u8>>),
    /// One carried with what's drawn (a signature's).
    Plain(&'a [u8]),
    /// A conversation's, as its pane keeps it.
    File(&'a Arc<[u8]>),
}

/// The same, held while the picture is kept.
#[derive(Clone)]
enum Source {
    Text(Arc<str>),
    Web(Arc<Vec<u8>>),
    Plain(Arc<[u8]>),
}

impl Given<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Given::Text(t) => t.as_bytes(),
            Given::Web(b) => b,
            Given::Plain(b) => b,
            Given::File(b) => b,
        }
    }

    /// A quick look at it, to tell most pictures apart: its length and a few pieces of it.
    fn look(&self) -> u64 {
        const PIECE: usize = 32;
        let bytes = self.bytes();
        let mut h = std::hash::DefaultHasher::new();
        bytes.len().hash(&mut h);
        for piece in bytes.chunks(PIECE).step_by((bytes.len() / PIECE / 16).max(1)) {
            piece.hash(&mut h);
        }
        h.finish()
    }

    /// Whether it's the very one held (all of it, not only as it looks).
    fn is(&self, held: &Source) -> bool {
        match (self, held) {
            (Given::Text(a), Source::Text(b)) => **a == **b,
            (Given::Web(a), Source::Web(b)) => Arc::ptr_eq(a, b) || a == &b,
            (Given::Plain(a), Source::Plain(b)) => **a == **b,
            (Given::File(a), Source::Plain(b)) => Arc::ptr_eq(a, b) || ***a == **b,
            _ => false,
        }
    }

    fn hold(&self) -> Source {
        match self {
            Given::Text(t) => Source::Text((*t).into()),
            Given::Web(b) => Source::Web((*b).clone()),
            Given::Plain(b) => Source::Plain((*b).into()),
            Given::File(b) => Source::Plain((*b).clone()),
        }
    }
}

impl Source {
    /// The bytes only this holds, but for a web picture's file: the session's while it holds it
    /// ([`Shelf::let_go`] counts it after).
    fn own_bytes(&self) -> usize {
        match self {
            Source::Text(t) => t.len(),
            Source::Web(_) => 0,
            Source::Plain(b) => b.len(),
        }
    }

    /// Whether both hold the very same bytes, in one place.
    fn same(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Text(a), Source::Text(b)) => Arc::ptr_eq(a, b),
            (Source::Web(a), Source::Web(b)) => Arc::ptr_eq(a, b),
            (Source::Plain(a), Source::Plain(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// What a picture is wanted as.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    /// A person's.
    Person,
    /// One in a message, at most so many pixels on a side.
    Fit(u32),
}

/// What the lane made: the picture, and for a person's, the size asked for.
struct Made {
    image: ColorImage,
    options: TextureOptions,
    /// The picture's own size, in pixels.
    own: egui::Vec2,
    sized: Option<(Cut, [u32; 2], ColorImage)>,
}

enum State {
    /// To be made, at this size first.
    Waiting(Cut, [u32; 2]),
    Asked(Receiver<Option<Made>>),
    /// Not a picture that can be shown.
    Failed,
    Person(Portrait),
    /// Its texture, and the picture's own size.
    Fit(TextureHandle, egui::Vec2),
}

struct Entry {
    look: u64,
    source: Source,
    want: Want,
    state: State,
    bytes: usize,
    /// The frame it was last drawn in, and last asked for in at this very size (another size of
    /// it is drawn while the one asked is made).
    used: u64,
    asked: u64,
}

/// The pictures kept, for all the windows.
#[derive(Default)]
struct Shelf {
    entries: Vec<Entry>,
    frame: u64,
    /// How big messages' pictures are, by their look, once each was made: one let go for room
    /// keeps its place in its message.
    known: HashMap<u64, egui::Vec2>,
}

fn shelf(ctx: &egui::Context) -> Arc<Mutex<Shelf>> {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Shelf>>>(egui::Id::unique("portraits")).clone())
}

/// A person's picture, to draw `cut` in `side` points; `None` until it's made (off the window's
/// thread: the initials show meanwhile), or when it can't be read.
pub(crate) fn person(ui: &Ui, photo: &Photo, cut: Cut, side: f32) -> Option<Portrait> {
    // Base64 takes a third more; what's further past the most a photo may be isn't even held.
    if photo.base64.is_empty() || photo.base64.len() > MAX_PHOTO * 2 {
        return None;
    }
    let px = pixels(side, ui.pixels_per_point());
    let shelf = shelf(ui.ctx());
    let mut shelf = lock(&shelf);
    match &shelf.get(ui.ctx(), Given::Text(&photo.base64), Want::Person, (cut, [px, px])).state {
        State::Person(p) => Some(p.clone()),
        _ => None,
    }
}

/// Where a picture of a message goes: how big it's drawn (points), and whether that's in sight
/// or near it. One far from it isn't made (nor kept), only its room.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub(crate) at: egui::Vec2,
    pub(crate) near: bool,
}

/// A picture of a message from the web, at most `most` pixels on a side, made for where it goes
/// (`place`, from its own size; `None` when there's nothing of it to see).
pub(crate) fn web(ctx: &egui::Context, data: &Arc<Vec<u8>>, most: u32, place: impl FnOnce(egui::Vec2) -> Option<Place>) -> Got {
    placed(ctx, Given::Web(data), most, place)
}

/// The same of one carried with what's drawn (a signature's).
pub(crate) fn carried(ctx: &egui::Context, data: &[u8], most: u32, place: impl FnOnce(egui::Vec2) -> Option<Place>) -> Got {
    placed(ctx, Given::Plain(data), most, place)
}

/// A conversation's picture shrunk to at most `px` pixels on a side: `None` until it's made (the
/// whole one is drawn meanwhile).
pub(crate) fn file_fit(ctx: &egui::Context, data: &Arc<[u8]>, px: u32) -> Option<TextureHandle> {
    fit(ctx, Given::File(data), px)
}

/// The pixels on a side a message's picture is first made at, when it may take `most`.
pub(crate) fn first(most: u32) -> u32 {
    most.min(FIRST)
}

/// The pixels on a side to make a message's picture at, `own` big and at most `most`, when it's
/// drawn `at` (points): about those it covers ([`reduced`]).
pub(crate) fn sized(ctx: &egui::Context, own: egui::Vec2, most: u32, at: egui::Vec2) -> u32 {
    let side = own.max_elem().max(1.0);
    let by = (most as f32 / side).min(1.0);
    match reduced(ctx, [own.x, own.y].map(|v| (v * by).max(1.0) as usize), at) {
        Some(px) => px,
        // Whole as it was first made.
        None if side <= first(most) as f32 => first(most),
        None => most,
    }
}

fn placed(ctx: &egui::Context, given: Given<'_>, most: u32, place: impl FnOnce(egui::Vec2) -> Option<Place>) -> Got {
    let shelf = shelf(ctx);
    let mut shelf = lock(&shelf);
    let look = given.look();
    let own = shelf.known.get(&look).copied();
    let px = match own {
        None => first(most),
        Some(own) => match place(own) {
            None => return Got::Unseen(own),
            Some(p) if !p.near => return shelf.standing(look, &given, false).map_or(Got::Unseen(own), |t| Got::Ready(t, own)),
            Some(p) => sized(ctx, own, most, p.at),
        },
    };
    match &shelf.get(ctx, given, Want::Fit(px), (Cut::Whole, [px, px])).state {
        State::Fit(tex, own) => return Got::Ready(tex.clone(), *own),
        State::Failed => return Got::Failed,
        _ => {}
    }
    // Another size of it, until this one is made.
    match (shelf.standing(look, &given, true), own) {
        (Some(tex), Some(own)) => Got::Ready(tex, own),
        _ => Got::Pending,
    }
}

fn fit(ctx: &egui::Context, given: Given<'_>, px: u32) -> Option<TextureHandle> {
    let shelf = shelf(ctx);
    let mut shelf = lock(&shelf);
    match &shelf.get(ctx, given, Want::Fit(px), (Cut::Whole, [px, px])).state {
        State::Fit(t, _) => Some(t.clone()),
        _ => None,
    }
}

/// The size to shrink a picture in a message to when it's shown `at` (points): `None` when its
/// texture (`tex` pixels) is hardly bigger than that, or is a small drawing. A few sizes only, so
/// a window being resized doesn't make one for each width it goes through.
pub(crate) fn reduced(ctx: &egui::Context, tex: [usize; 2], at: egui::Vec2) -> Option<u32> {
    let [w, h] = tex.map(|v| v.max(1) as f32);
    let (side, scale) = (w.max(h), ctx.pixels_per_point());
    let by = (at.x * scale / w).max(at.y * scale / h);
    if side < 96.0 || !at.is_finite() || by * 1.5 >= 1.0 {
        return None;
    }
    let shown = (side * by).ceil();
    // 64, 96, 128, 192, 256…
    let mut step = 64.0f32;
    while step < shown {
        step = if step * 1.5 >= shown { step * 1.5 } else { step * 2.0 };
    }
    (step < side).then_some(step as u32)
}

impl Shelf {
    /// The picture `given`, asked for (at `first`) when it isn't here yet.
    fn get(&mut self, ctx: &egui::Context, given: Given<'_>, want: Want, first: (Cut, [u32; 2])) -> &Entry {
        let look = given.look();
        let at = match self.entries.iter().position(|e| e.look == look && e.want == want && given.is(&e.source)) {
            Some(i) => i,
            None => {
                // Held once, whatever its sizes.
                let held = self.entries.iter().find(|e| e.look == look && given.is(&e.source)).map(|e| e.source.clone());
                let source = held.unwrap_or_else(|| given.hold());
                let state = State::Waiting(first.0, first.1);
                self.entries.push(Entry { look, bytes: source.own_bytes(), source, want, state, used: 0, asked: 0 });
                // It's asked of the lane once this frame is drawn.
                ctx.request_repaint();
                self.entries.len() - 1
            }
        };
        let e = &mut self.entries[at];
        e.used = self.frame;
        e.asked = self.frame;
        e
    }

    /// The biggest texture there is of a message's picture; counted as drawn in this frame when
    /// it `counts`.
    fn standing(&mut self, look: u64, given: &Given<'_>, counts: bool) -> Option<TextureHandle> {
        let frame = self.frame;
        let side = |e: &Entry| if let State::Fit(t, _) = &e.state { t.size().into_iter().max() } else { None };
        let e = self.entries.iter_mut().filter(|e| e.look == look && side(e).is_some() && given.is(&e.source)).max_by_key(|e| side(e))?;
        if counts {
            e.used = frame;
        }
        if let State::Fit(t, _) = &e.state { Some(t.clone()) } else { None }
    }
}

/// Once a frame, after drawing: the pictures drawn that aren't made yet go to the pictures lane
/// (or are made here, a few a frame, where there's none), those it made are taken, and those shown
/// least recently are let go past what's kept.
pub(crate) fn end_frame(ctx: &egui::Context, services: &mut dyn Services) {
    let shelf = shelf(ctx);
    let mut shelf = lock(&shelf);
    let frame = shelf.frame;
    shelf.frame = frame.wrapping_add(1);
    if shelf.entries.is_empty() {
        return;
    }
    // Scrolled by before its turn came: asked for again if it's shown again.
    shelf.entries.retain(|e| e.used == frame || !matches!(e.state, State::Waiting(..)));
    let limit = ctx.input(|i| i.max_texture_side).try_into().unwrap_or(u32::MAX);
    let mut out = shelf.entries.iter().filter(|e| matches!(e.state, State::Asked(_))).count();
    let mut here = 0;
    let mut landed: Vec<(u64, u32, Source, egui::Vec2)> = Vec::new();
    for e in &mut shelf.entries {
        if let State::Waiting(cut, first) = e.state {
            if out >= OUT || here >= INLINE {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                break;
            }
            let (tx, rx) = channel();
            let (source, want, ctx) = (e.source.clone(), e.want, ctx.clone());
            let work = Work {
                run: Box::new(move || {
                    let _ = tx.send(make(&source, want, cut, first, limit));
                    ctx.request_repaint();
                }),
                cancelled: Arc::new(AtomicBool::new(false)),
                // Small, and in sight: before a message's pictures.
                first: true,
            };
            e.state = State::Asked(rx);
            out += 1;
            if let Err(work) = services.background(Lane::Pictures, work) {
                (work.run)();
                here += 1;
            }
        }
        if let State::Asked(rx) = &e.state {
            match rx.try_recv() {
                Ok(made) => {
                    e.land(ctx, made);
                    if let (State::Fit(_, own), Want::Fit(px)) = (&e.state, e.want) {
                        landed.push((e.look, px, e.source.clone(), *own));
                    }
                    ctx.request_repaint();
                }
                // The work ended without an answer: none to show.
                Err(TryRecvError::Disconnected) => e.state = State::Failed,
                Err(TryRecvError::Empty) => {}
            }
        }
    }
    for (look, px, source, own) in landed {
        // The bigger one drawn meanwhile isn't needed any more.
        shelf.entries.retain(|e| !(e.asked != frame && e.look == look && matches!(e.want, Want::Fit(p) if p > px) && e.source.same(&source)));
        if shelf.known.len() >= ENTRIES && !shelf.known.contains_key(&look) {
            shelf.known.clear();
        }
        shelf.known.insert(look, own);
    }
    shelf.let_go(frame, HELD, ENTRIES);
}

/// A picture made from its bytes. Pure: it runs on the pictures lane. A panic (the decoder's are
/// caught there already) is no picture.
fn make(source: &Source, want: Want, cut: Cut, first: [u32; 2], limit: u32) -> Option<Made> {
    std::panic::catch_unwind(|| {
        let decode = |data: &[u8]| match want {
            Want::Person => crate::reading::decode_pixels_bounded(data, SIDE, limit),
            Want::Fit(px) => crate::reading::decode_pixels_bounded(data, px, limit),
        };
        let (image, options, own) = match source {
            Source::Text(t) => decode(&base64_decode(t).filter(|b| b.len() <= MAX_PHOTO)?)?,
            Source::Web(b) => decode(b)?,
            Source::Plain(b) => decode(b)?,
        };
        let sized = (want == Want::Person).then(|| {
            let to = if cut == Cut::Whole { whole_size(&image, first) } else { first };
            (cut, to, shrunk(&image, cut, to))
        });
        Some(Made { image, options, own, sized })
    })
    .ok()
    .flatten()
}

impl Entry {
    fn land(&mut self, ctx: &egui::Context, made: Option<Made>) {
        let state = made.and_then(|m| {
            self.bytes = self.source.own_bytes().saturating_add(m.image.pixels.len().saturating_mul(4));
            Some(match self.want {
                Want::Person => {
                    let p = Portrait::new("portrait", m.image)?;
                    if let Some((cut, to, image)) = m.sized {
                        let _ = p.add(ctx, &mut lock(&p.0.sizes), cut, to, image);
                    }
                    State::Person(p)
                }
                Want::Fit(_) => State::Fit(ctx.load_texture("picture-fit", m.image, m.options), m.own),
            })
        });
        self.state = state.unwrap_or(State::Failed);
    }
}

impl Shelf {
    /// The pictures shown least recently let go, never one drawn in `frame`, until at most `bytes`
    /// and `count` are kept.
    fn let_go(&mut self, frame: u64, bytes: usize, count: usize) {
        // The web pictures' files the session let go of, which only this keeps now, and how many
        // entries share each: one takes its room once, until the last of them goes.
        let mut files: HashMap<*const Vec<u8>, usize> = HashMap::new();
        for e in &self.entries {
            if let Source::Web(b) = &e.source {
                *files.entry(Arc::as_ptr(b)).or_default() += 1;
            }
        }
        for e in &self.entries {
            if let Source::Web(b) = &e.source
                && files.get(&Arc::as_ptr(b)).is_some_and(|n| Arc::strong_count(b) > *n)
            {
                files.remove(&Arc::as_ptr(b));
            }
        }
        let mut held = 0usize;
        let mut told = std::collections::HashSet::new();
        for e in &self.entries {
            held = held.saturating_add(e.bytes);
            if let Source::Web(b) = &e.source
                && files.contains_key(&Arc::as_ptr(b))
                && told.insert(Arc::as_ptr(b))
            {
                held = held.saturating_add(b.len());
            }
        }
        if held <= bytes && self.entries.len() <= count {
            return;
        }
        // The most recently drawn last.
        self.entries.sort_by_key(|e| e.used);
        let mut left = self.entries.len();
        self.entries.retain(|e| {
            let go = e.used != frame && (held > bytes || left > count);
            if go {
                held = held.saturating_sub(e.bytes);
                left -= 1;
                if let Source::Web(b) = &e.source
                    && let Some(n) = files.get_mut(&Arc::as_ptr(b))
                {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        held = held.saturating_sub(b.len());
                    }
                }
            }
            !go
        });
    }
}

#[cfg(test)]
mod tests;
