// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pictures the Teams worker sends (images kept with a message, those of the files shared, people's
//! photos, images from elsewhere the user clicked), decoded on a thread of their own ([`Decoder`]) and kept as
//! [`Portrait`]s, shrunk smoothly to the pixels they cover: photos by user for the session, images
//! by picture at a thumbnail's size within a budget of bytes (the least recently shown let go,
//! asked for again once back on screen), and the one opened big decoded whole only then. The
//! engine's queue of them is emptied every frame, whatever the module (`TeamsQueue::apply`), and what's
//! decoded becomes textures every frame (`MailApp::logic`).
//!
//! What is hostile here: the bytes (a sender chose them, or their server did). They're decoded
//! off the window's thread, behind `catch_unwind`, within [`MAX_PIXELS`] pixels and
//! [`MAX_ALLOC`] bytes ([`decode_bounded`]); one past those, or one that panics the decoder, is a
//! placeholder ([`Shown::Failed`]) and the thread goes on. How much: at most [`WAITING_MAX`]
//! wait, [`CHANNEL`] are with the thread, [`IMAGES_BYTES`] of images (each at most
//! [`THUMB_SIDE`] on a side) and [`SOURCES_BYTES`] of their files are kept, [`PHOTOS_MAX`]
//! photos and [`PHOTOS_BYTES`] of them, [`AVATARS_BYTES`] of Talk's avatars (each once
//! by its content, the least recently shown let go), and one picture whole ([`WHOLE_SIDE`]) while the viewer shows it.

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};

use egui::{ColorImage, TextureHandle, TextureOptions, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::Picture;

use super::chat::THUMB;
use crate::look::portraits::{self, Portrait};
use crate::reading::pictures::{SMALL_DRAWING, decode_bounded};

/// The most pixels a picture may have, and the most bytes its decoding may take.
pub(crate) const MAX_PIXELS: u64 = 40_000_000;
pub(crate) const MAX_ALLOC: u64 = 64 << 20;
/// The pictures handed to the thread at once, and its answers waiting.
pub(crate) const CHANNEL: usize = 32;
/// The longest side an image is kept at (its thumbnail, sharp at twice its size), one opened in
/// the viewer, and a photo (the largest round one is 36 points: sharp at three times).
pub(crate) const THUMB_SIDE: u32 = 640;
const WHOLE_SIDE: u32 = 1600;
const PHOTO_SIDE: u32 = 128;
/// The most pictures waiting for the thread: past it the oldest is given up (a placeholder).
const WAITING_MAX: usize = 64;
/// The most bytes of images kept, and of their files (to open them big): past it the least
/// recently shown go (never one shown in the last two frames). The most photos, and their bytes.
pub(crate) const IMAGES_BYTES: usize = 48 << 20;
const SOURCES_BYTES: usize = 32 << 20;
const PHOTOS_MAX: usize = 2_000;
const PHOTOS_BYTES: usize = 64 << 20;
/// The most avatars of Talk's conversations kept, those that can't be shown among them, and the
/// most bytes of them.
const AVATARS_MAX: usize = 2_000;
const AVATARS_BYTES: usize = 32 << 20;
/// The most pictures remembered as let go, until the pane asks for them again.
const LET_GO_MAX: usize = 1_000;
/// The most textures made in a frame.
const MADE_A_FRAME: usize = 8;

/// How a picture's bytes become pixels, at most `side` on a side; `None`: not a picture.
pub(crate) type Decode = fn(&[u8], u32) -> Option<ColorImage>;

/// A picture's pixels: decoded within the limits, shrunk to `side`.
pub(crate) fn pixels(data: &[u8], side: u32) -> Option<ColorImage> {
    let img = decode_bounded(data, MAX_PIXELS, MAX_ALLOC)?;
    let img = if img.width() > side || img.height() > side { img.thumbnail(side, side) } else { img }.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

/// What became of an image: its pixels to draw, or a placeholder (it couldn't be shown).
#[derive(Clone)]
pub(crate) enum Shown {
    Ready(Portrait),
    Failed,
    /// The worker said it can't be had: drawn still, never asked again.
    Unavailable,
}

/// A picture for the thread: its bytes, its longest side, and whether it's the one opened big.
struct Work {
    picture: Picture,
    bytes: Arc<[u8]>,
    side: u32,
    whole: bool,
}

/// A picture's pixels, and a thumbnail's already at the size it's first drawn at.
type Pixels = (ColorImage, Option<([u32; 2], ColorImage)>);
type Done = (Picture, bool, Option<Pixels>);

/// How an image is drawn: a small drawing crisply when it's enlarged.
fn options(image: &ColorImage) -> TextureOptions {
    if image.size[0].max(image.size[1]) < 96 { SMALL_DRAWING } else { TextureOptions::LINEAR }
}

/// The pixels of an image of `size` as a thumbnail on a screen of `scale`: a pixel a point, at
/// most [`THUMB`] big.
fn thumb_pixels(size: [usize; 2], scale: f32) -> [u32; 2] {
    let size = vec2(size[0].max(1) as f32, size[1].max(1) as f32);
    let at = size * (THUMB.x / size.x).min(THUMB.y / size.y).min(1.0);
    [at.x, at.y].map(|v| (v * scale).round().clamp(1.0, 4096.0) as u32)
}

/// A picture made on the thread: its pixels, and a thumbnail's shrunk to the size it's drawn at
/// first, so that the window doesn't have to.
fn made(decode: Decode, w: &Work, scale: f32) -> Option<Pixels> {
    std::panic::catch_unwind(|| {
        let image = decode(&w.bytes, w.side)?;
        let to = thumb_pixels(image.size, scale);
        let thumb = !w.whole && !matches!(w.picture, Picture::Photo { .. } | Picture::Avatar { .. });
        let first = (thumb && image.size.iter().zip(to).any(|(own, to)| *own > to as usize)).then(|| (to, portraits::shrunk_to(&image, to)));
        Some((image, first))
    })
    .ok()
    .flatten()
}

/// One thread that decodes pictures, started on the first, fed through a channel of
/// [`CHANNEL`]. A decoding that panics answers `None`; the thread goes on.
pub(crate) struct Decoder {
    decode: Decode,
    to: Option<SyncSender<Work>>,
    from: Option<Receiver<Done>>,
    /// Pictures with the thread, not answered yet.
    out: usize,
    /// The thread couldn't start: every picture is a placeholder, but in the browser, which has none.
    no_thread: bool,
    /// The picture made without it, in the browser.
    here: Option<Done>,
}

impl Default for Decoder {
    fn default() -> Decoder {
        Decoder::new(pixels)
    }
}

impl Decoder {
    pub(crate) fn new(decode: Decode) -> Decoder {
        Decoder { decode, to: None, from: None, out: 0, no_thread: false, here: None }
    }

    /// The thread, started now if it isn't yet; whether there is one.
    fn started(&mut self, ctx: &egui::Context) -> bool {
        if self.to.is_some() {
            return true;
        }
        if self.no_thread {
            return false;
        }
        let (to, work) = sync_channel::<Work>(CHANNEL);
        let (done, from) = sync_channel::<Done>(CHANNEL);
        let (decode, ctx) = (self.decode, ctx.clone());
        let started = std::thread::Builder::new().name("teams-pictures".into()).spawn(move || {
            for w in work {
                let pixels = made(decode, &w, ctx.pixels_per_point());
                if done.send((w.picture, w.whole, pixels)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        match started {
            Ok(_) => {
                self.to = Some(to);
                self.from = Some(from);
                self.out = 0;
                true
            }
            Err(e) => {
                if !cfg!(target_arch = "wasm32") {
                    log::warn!("teams: the pictures' thread didn't start ({e}); pictures aren't shown");
                }
                self.no_thread = true;
                false
            }
        }
    }

    /// `work` handed to the thread; given back when its queue is full.
    fn send(&mut self, ctx: &egui::Context, work: Work) -> Result<(), Option<Work>> {
        if !self.started(ctx) {
            // The browser has none: made here, one a frame. Only the sample's own pictures get there
            // (neither Teams nor Talk is signed in to from the browser), so none is a stranger's.
            if !cfg!(target_arch = "wasm32") {
                return Err(None);
            }
            if self.here.is_some() {
                return Err(Some(work));
            }
            let pixels = made(self.decode, &work, ctx.pixels_per_point());
            self.here = Some((work.picture, work.whole, pixels));
            return Ok(());
        }
        let Some(to) = &self.to else { return Err(Some(work)) };
        match to.try_send(work) {
            Ok(()) => {
                self.out = self.out.saturating_add(1);
                Ok(())
            }
            Err(TrySendError::Full(work)) => Err(Some(work)),
            // The thread is gone: started again for the next.
            Err(TrySendError::Disconnected(work)) => {
                self.stopped();
                Err(Some(work))
            }
        }
    }

    /// An answer of the thread, if one is in.
    fn answer(&mut self) -> Option<Done> {
        if let Some(done) = self.here.take() {
            return Some(done);
        }
        let from = self.from.as_ref()?;
        match from.try_recv() {
            Ok(done) => {
                self.out = self.out.saturating_sub(1);
                Some(done)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.stopped();
                None
            }
        }
    }

    fn stopped(&mut self) {
        self.to = None;
        self.from = None;
        self.out = 0;
    }

    /// Whether its thread is running.
    #[cfg(test)]
    pub(crate) fn alive(&self) -> bool {
        self.to.is_some()
    }
}

/// An image kept: what became of it, its bytes, and the frame it was last shown in.
struct Image {
    shown: Shown,
    bytes: usize,
    seen: Cell<u64>,
}

/// An avatar kept: its pixels (none: it can't be shown), and the frame it was last shown in.
struct Face {
    portrait: Option<Portrait>,
    seen: Cell<u64>,
}

/// What a round picture takes: its pixels and as much of textures.
fn round_bytes(p: &Portrait) -> usize {
    (p.size().x * p.size().y) as usize * 8
}

/// The Teams pictures: those waiting, and those decoded, as textures.
#[derive(Default)]
pub(crate) struct TeamsPictures {
    pub(crate) decoder: Decoder,
    waiting: VecDeque<Work>,
    /// Images (kept with a message, or from elsewhere), and their bytes together.
    images: HashMap<Picture, Image>,
    held: usize,
    /// Their files, to open them big, oldest first, and their bytes together.
    sources: HashMap<Picture, Arc<[u8]>>,
    sources_order: VecDeque<Picture>,
    sources_held: usize,
    /// Images let go for room, for the pane to ask for again once they're on screen, oldest
    /// first, at most [`LET_GO_MAX`]; whether some were forgotten past it (the pane then asks
    /// again for every message's pictures that aren't there).
    let_go: VecDeque<Picture>,
    let_go_lost: bool,
    /// The picture the viewer shows, and its whole texture once decoded; whether its decoding
    /// was asked for, and whether it was asked of the worker again (its file let go).
    whole: Option<(Picture, Option<TextureHandle>)>,
    whole_sent: bool,
    whole_asked: bool,
    /// Photos by user, for the session; a photo that couldn't be shown isn't kept (the initials
    /// stay).
    photos: HashMap<String, Portrait>,
    photos_held: usize,
    /// The avatars of Talk's conversations by the SHA-256 of their image, and their bytes together;
    /// those let go for room, for the engine to be told.
    faces: HashMap<String, Face>,
    faces_held: usize,
    faces_gone: Vec<String>,
    /// The frames made so far.
    frame: u64,
    /// The account and the chat they were for.
    account: String,
    open: Option<String>,
    /// The Talk room (its row's id) and the Webex space whose shared images' previews are kept, and
    /// those whose bytes came and aren't textures yet (waiting for the thread, or with it).
    rooms_open: [Option<String>; 2],
    decoding: HashSet<Picture>,
}

impl TeamsPictures {
    /// The pictures the engine holds taken (every frame, whatever the module): another account
    /// signed in, nothing of the last one's is kept; another chat opened, its images go (the
    /// engine asks them again when it's opened again).
    pub(crate) fn take(&mut self, s: &mut Session) {
        if self.account != s.prefs.teams.object_id {
            self.account.clone_from(&s.prefs.teams.object_id);
            // (Talk's avatars aren't that account's.)
            self.waiting.retain(|w| matches!(w.picture, Picture::Avatar { .. }));
            self.forget(|p| !matches!(p, Picture::Avatar { .. }));
            self.photos.clear();
            self.photos_held = 0;
        }
        if self.open != s.teams.open {
            self.open.clone_from(&s.teams.open);
            let open = self.open.clone();
            let other = move |p: &Picture| p.of_chat().is_some_and(|chat| Some(chat) != open.as_deref());
            self.waiting.retain(|w| !other(&w.picture));
            self.forget(other);
        }
        // Talk's previews and Webex's: the room left, the previews of its images go with it.
        let open = [&s.talk_chats.open, &s.webex_chats.open];
        if self.rooms_open.iter().ne(open) {
            self.rooms_open = open.map(Clone::clone);
            let open = self.rooms_open.clone();
            let other = move |p: &Picture| matches!(p, Picture::Shared { room, .. } if !open.iter().flatten().any(|o| o == room));
            self.waiting.retain(|w| !other(&w.picture));
            self.forget(other);
        }
        for (picture, bytes) in s.talk_chats.take_previews().into_iter().chain(s.webex_chats.take_previews()) {
            // Only the open room's; a preview isn't kept to open big (a click opens the file).
            if self.wanted(&picture) {
                self.decoding.insert(picture.clone());
                self.waiting.push_back(Work { picture, bytes: bytes.into(), side: THUMB_SIDE, whole: false });
            }
        }
        // Talk's avatars, each image once whatever shows it.
        for (picture, bytes) in s.talk_chats.take_avatars() {
            let here = matches!(&picture, Picture::Avatar { hash } if self.faces.contains_key(hash));
            if !here && self.decoding.insert(picture.clone()) {
                self.waiting.push_back(Work { picture, bytes: bytes.into(), side: PHOTO_SIDE, whole: false });
            }
        }
        for picture in s.talk_chats.take_no_previews().into_iter().chain(s.webex_chats.take_no_previews()) {
            if self.wanted(&picture) {
                self.waiting.retain(|w| w.picture != picture);
                self.keep(picture, Shown::Unavailable, 0);
            }
        }
        for (picture, bytes) in s.teams.take_pictures() {
            let bytes: Arc<[u8]> = bytes.into();
            let side = match picture {
                Picture::Photo { .. } => PHOTO_SIDE,
                // Not opened big: a click opens the file.
                Picture::File { .. } => {
                    if !self.wanted(&picture) {
                        continue;
                    }
                    self.decoding.insert(picture.clone());
                    THUMB_SIDE
                }
                _ => {
                    self.keep_source(&picture, bytes.clone());
                    THUMB_SIDE
                }
            };
            self.waiting.push_back(Work { picture, bytes, side, whole: false });
        }
        for picture in s.teams.take_no_pictures() {
            if self.wanted(&picture) {
                self.waiting.retain(|w| w.picture != picture);
                self.keep(picture, Shown::Unavailable, 0);
            }
        }
        self.bound_waiting();
        for hash in self.faces_gone.drain(..) {
            s.talk_chats.avatar_let_go(&hash);
        }
    }

    /// Past [`WAITING_MAX`] waiting, the oldest thumbnails are given up (placeholders); the
    /// picture opened big is never one of them (its thumbnail stays as it is).
    fn bound_waiting(&mut self) {
        while self.waiting.len() > WAITING_MAX {
            let Some(i) = self.waiting.iter().position(|w| !w.whole) else { break };
            if let Some(w) = self.waiting.remove(i) {
                if let Picture::Avatar { hash } = &w.picture {
                    // Never looked at: asked for again once on screen.
                    self.faces_gone.push(hash.clone());
                    self.decoding.remove(&w.picture);
                } else {
                    self.keep(w.picture, Shown::Failed, 0);
                }
            }
        }
    }

    /// The images `gone` takes let go, with their files and the whole one.
    fn forget(&mut self, gone: impl Fn(&Picture) -> bool) {
        self.decoding.retain(|p| !gone(p));
        self.images.retain(|p, _| !gone(p));
        self.held = self.images.values().map(|i| i.bytes).sum();
        self.sources.retain(|p, _| !gone(p));
        self.sources_order.retain(|p| !gone(p));
        self.sources_held = self.sources.values().map(|b| b.len()).sum();
        self.let_go.retain(|p| !gone(p));
        if self.whole.as_ref().is_some_and(|(p, _)| gone(p)) {
            self.whole = None;
        }
    }

    /// An image's file kept (to open it big), the oldest let go past [`SOURCES_BYTES`].
    fn keep_source(&mut self, picture: &Picture, bytes: Arc<[u8]>) {
        if let Some(old) = self.sources.insert(picture.clone(), bytes.clone()) {
            self.sources_held = self.sources_held.saturating_sub(old.len());
        } else {
            self.sources_order.push_back(picture.clone());
        }
        self.sources_held = self.sources_held.saturating_add(bytes.len());
        while self.sources_held > SOURCES_BYTES {
            let Some(old) = self.sources_order.pop_front() else { break };
            if let Some(b) = self.sources.remove(&old) {
                self.sources_held = self.sources_held.saturating_sub(b.len());
            }
        }
    }

    /// The pictures waiting handed to the thread, and what it decoded made into textures (a few
    /// a frame). Every frame.
    pub(crate) fn made(&mut self, ctx: &egui::Context) {
        self.frame = self.frame.saturating_add(1);
        self.ask_whole();
        while let Some(work) = self.waiting.pop_front() {
            match self.decoder.send(ctx, work) {
                Ok(()) => {}
                Err(Some(work)) => {
                    self.waiting.push_front(work);
                    break;
                }
                Err(None) => {
                    // No thread: none can be shown.
                    let failed: Vec<Picture> = self.waiting.drain(..).filter(|w| !w.whole).map(|w| w.picture).collect();
                    for p in failed {
                        self.keep(p, Shown::Failed, 0);
                    }
                    break;
                }
            }
        }
        for _ in 0..MADE_A_FRAME {
            let Some((picture, whole, pixels)) = self.decoder.answer() else { break };
            // Another account's, or another chat's: the thread was still at it.
            if !self.wanted(&picture) {
                continue;
            }
            if let Picture::Photo { user } = picture {
                self.keep_photo(user, pixels.map(|(image, _)| image));
                continue;
            }
            if let Picture::Avatar { hash } = picture {
                self.keep_face(hash, pixels.map(|(image, _)| image));
                continue;
            }
            if whole {
                if let Some((p, tex)) = &mut self.whole
                    && *p == picture
                {
                    *tex = pixels.map(|(image, _)| {
                        let options = options(&image);
                        ctx.load_texture("teams-picture", image, options)
                    });
                }
                continue;
            }
            let bytes = |i: &ColorImage| i.size[0].saturating_mul(i.size[1]).saturating_mul(4);
            let image = pixels.and_then(|(image, first)| {
                // Its pixels, and a texture of them as it's drawn.
                let held = bytes(&image).saturating_add(first.as_ref().map_or_else(|| bytes(&image), |(_, small)| bytes(small)));
                let options = options(&image);
                let portrait = Portrait::drawing("teams-picture", image, options)?;
                if let Some((to, small)) = first {
                    portrait.ready_at(ctx, to, small);
                }
                Some((portrait, held))
            });
            match image {
                Some((portrait, bytes)) => self.keep(picture, Shown::Ready(portrait), bytes),
                None => self.keep(picture, Shown::Failed, 0),
            }
        }
        if !self.waiting.is_empty() || self.decoder.out > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// The picture the viewer shows decoded whole, from its file, once.
    fn ask_whole(&mut self) {
        let Some((picture, None)) = &self.whole else { return };
        if self.whole_sent {
            return;
        }
        let Some(bytes) = self.sources.get(picture).cloned() else { return };
        self.whole_sent = true;
        self.waiting.push_front(Work { picture: picture.clone(), bytes, side: WHOLE_SIDE, whole: true });
    }

    /// Whether a picture decoded is still wanted: a photo of this account's, an image of the open
    /// chat or from elsewhere, a Talk conversation's avatar.
    fn wanted(&self, p: &Picture) -> bool {
        match p {
            Picture::Hosted { chat, .. } | Picture::File { chat, .. } => self.open.as_deref() == Some(chat.as_str()),
            // An avatar is of the list's, whatever conversation is open.
            Picture::Photo { .. } | Picture::Outside { .. } | Picture::Avatar { .. } => true,
            Picture::Shared { room, .. } => self.rooms_open.iter().flatten().any(|o| o == room),
        }
    }

    /// Whether a preview's bytes, or a file's image, came and it isn't a texture (or a placeholder) yet.
    pub(crate) fn decoding(&self, p: &Picture) -> bool {
        self.decoding.contains(p)
    }

    /// A person's photo decoded (or not one: the initials stay). It's shrunk smoothly to each
    /// size it's drawn at ([`Portrait`]).
    fn keep_photo(&mut self, user: String, pixels: Option<ColorImage>) {
        let Some(photo) = pixels.and_then(|image| Portrait::new("teams-photo", image)) else { return };
        let old = self.photos.get(&user).map(round_bytes);
        let held = self.photos_held.saturating_sub(old.unwrap_or(0)).saturating_add(round_bytes(&photo));
        // Past the most kept, a new one's person keeps their initials.
        if held <= PHOTOS_BYTES && (self.photos.len() < PHOTOS_MAX || old.is_some()) {
            self.photos_held = held;
            self.photos.insert(user, photo);
        }
    }

    /// An avatar decoded, or one that can't be shown (its conversations keep the drawing of their
    /// kind). Past the most kept, the least recently shown go, never those on screen.
    fn keep_face(&mut self, hash: String, pixels: Option<ColorImage>) {
        self.decoding.remove(&Picture::Avatar { hash: hash.clone() });
        let held = |f: &Face| f.portrait.as_ref().map_or(0, round_bytes);
        let face = Face { portrait: pixels.and_then(|image| Portrait::new("talk-avatar", image)), seen: Cell::new(self.frame) };
        self.faces_held = self.faces_held.saturating_add(held(&face));
        if let Some(old) = self.faces.insert(hash, face) {
            self.faces_held = self.faces_held.saturating_sub(held(&old));
        }
        while self.faces_held > AVATARS_BYTES || self.faces.len() > AVATARS_MAX {
            let recent = self.frame.saturating_sub(2);
            let oldest = self.faces.iter().filter(|(_, f)| f.seen.get() < recent).min_by_key(|(_, f)| f.seen.get()).map(|(h, _)| h.clone());
            let Some(hash) = oldest else { break };
            if let Some(gone) = self.faces.remove(&hash) {
                self.faces_held = self.faces_held.saturating_sub(held(&gone));
            }
            self.faces_gone.push(hash);
        }
    }

    fn keep(&mut self, picture: Picture, shown: Shown, bytes: usize) {
        if let Picture::Avatar { hash } = picture {
            return self.keep_face(hash, None);
        }
        // A photo given up leaves its person their initials.
        if matches!(picture, Picture::Photo { .. }) {
            return;
        }
        self.decoding.remove(&picture);
        let image = Image { shown, bytes, seen: Cell::new(self.frame) };
        if let Some(old) = self.images.insert(picture, image) {
            self.held = self.held.saturating_sub(old.bytes);
        }
        self.held = self.held.saturating_add(bytes);
        // Past the budget, the least recently shown go; those on screen stay.
        while self.held > IMAGES_BYTES {
            let recent = self.frame.saturating_sub(2);
            let oldest = self
                .images
                .iter()
                .filter(|(_, i)| !matches!(i.shown, Shown::Unavailable) && i.seen.get() < recent)
                .min_by_key(|(_, i)| i.seen.get())
                .map(|(p, _)| p.clone());
            let Some(old) = oldest else { break };
            if let Some(i) = self.images.remove(&old) {
                self.held = self.held.saturating_sub(i.bytes);
            }
            if let Some(b) = self.sources.remove(&old) {
                self.sources_held = self.sources_held.saturating_sub(b.len());
                self.sources_order.retain(|p| *p != old);
            }
            self.let_go_push(old);
        }
    }

    /// An image let go for room, remembered for the pane (the oldest forgotten past
    /// [`LET_GO_MAX`]).
    fn let_go_push(&mut self, picture: Picture) {
        while self.let_go.len() >= LET_GO_MAX {
            self.let_go.pop_front();
            self.let_go_lost = true;
        }
        self.let_go.push_back(picture);
    }

    /// The images let go for room since last asked, and whether some were forgotten: the pane
    /// asks for them again once on screen.
    pub(crate) fn take_let_go(&mut self) -> (Vec<Picture>, bool) {
        (self.let_go.drain(..).collect(), std::mem::take(&mut self.let_go_lost))
    }

    /// The picture the viewer shows (none: closed). Whether it has to be asked of the worker
    /// again (its file was let go), once.
    pub(crate) fn view(&mut self, picture: Option<&Picture>) -> bool {
        if self.whole.as_ref().map(|(p, _)| p) != picture {
            self.whole = picture.map(|p| (p.clone(), None));
            self.whole_sent = false;
            self.whole_asked = false;
        }
        let missing = picture.is_some_and(|p| !self.sources.contains_key(p));
        if missing && !self.whole_asked {
            self.whole_asked = true;
            return true;
        }
        if !missing {
            // Asked again and come back: it can be decoded whole now.
            self.whole_asked = false;
        }
        false
    }

    /// The picture the viewer shows, whole, once decoded.
    pub(crate) fn whole(&self, picture: &Picture) -> Option<&TextureHandle> {
        self.whole.as_ref().filter(|(p, _)| p == picture).and_then(|(_, t)| t.as_ref())
    }

    /// An image's file, while it's kept.
    pub(crate) fn source(&self, picture: &Picture) -> Option<&Arc<[u8]>> {
        self.sources.get(picture)
    }

    /// An image as it stands (none while it's waited for, or once let go); it counts as shown in
    /// this frame.
    pub(crate) fn image(&self, p: &Picture) -> Option<&Shown> {
        let image = self.images.get(p)?;
        image.seen.set(self.frame);
        Some(&image.shown)
    }

    /// A person's photo, once it came.
    pub(crate) fn photo(&self, user: &str) -> Option<&Portrait> {
        self.photos.get(user)
    }

    /// The avatar whose image is `hash`, once decoded; it counts as shown in this frame.
    pub(crate) fn avatar(&self, hash: &str) -> Option<&Portrait> {
        let face = self.faces.get(hash)?;
        face.seen.set(self.frame);
        face.portrait.as_ref()
    }

    /// Whether some pictures wait for the thread or are with it.
    #[cfg(test)]
    pub(crate) fn busy(&self) -> bool {
        !self.waiting.is_empty() || self.decoder.out > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image of a few pixels.
    fn small() -> Portrait {
        Portrait::new("t", ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16])).unwrap()
    }

    fn hosted(i: usize) -> Picture {
        Picture::Hosted { chat: "19:pane@thread.v2".into(), message: format!("m{i}"), hosted: "h1".into() }
    }

    /// Past the most waiting, the oldest thumbnails are given up, never the picture opened big:
    /// its thumbnail stays shown and it's still decoded whole.
    #[test]
    fn the_picture_opened_big_is_never_given_up_for_room() {
        let mut pics = TeamsPictures::default();
        let big = hosted(0);
        pics.keep(big.clone(), Shown::Ready(small()), 16);
        pics.keep_source(&big, Arc::from(vec![1u8, 2, 3]));
        assert!(!pics.view(Some(&big)));
        pics.ask_whole();
        assert!(pics.waiting.front().is_some_and(|w| w.whole), "the whole one first");
        for i in 1..=WAITING_MAX + 5 {
            pics.waiting.push_back(Work { picture: hosted(i), bytes: Arc::from(vec![0u8]), side: THUMB_SIDE, whole: false });
        }
        pics.bound_waiting();
        assert_eq!(pics.waiting.len(), WAITING_MAX);
        assert!(pics.waiting.iter().any(|w| w.whole && w.picture == big), "still to be decoded whole");
        assert!(matches!(pics.images.get(&big).map(|i| &i.shown), Some(Shown::Ready(_))), "its thumbnail stays");
        assert!(matches!(pics.images.get(&hosted(1)).map(|i| &i.shown), Some(Shown::Failed)), "the oldest thumbnail given up");
    }

    /// Fills the images' budget at frame 20 with `entry` kept since frame 0: the entry's fate.
    fn fill_the_budget(pics: &mut TeamsPictures, entry: Shown) {
        pics.keep(hosted(0), entry, 0);
        pics.frame = 10;
        pics.keep(hosted(1), Shown::Ready(small()), IMAGES_BYTES / 2 + 1);
        pics.frame = 20;
        pics.keep(hosted(2), Shown::Ready(small()), IMAGES_BYTES / 2 + 1);
    }

    /// A picture said not available keeps its entry when the budget fills (the pane would ask for
    /// an evicted one again, the engine would swallow it, and "Picture" would stay): it is still
    /// drawn "Picture not available".
    #[test]
    fn an_unavailable_picture_survives_a_full_budget() {
        let mut pics = TeamsPictures::default();
        fill_the_budget(&mut pics, Shown::Unavailable);
        assert!(matches!(pics.image(&hosted(0)), Some(Shown::Unavailable)), "still there, still not available");
        assert!(pics.image(&hosted(1)).is_none(), "an older image was let go instead");
        let (gone, _) = pics.take_let_go();
        assert!(!gone.contains(&hosted(0)) && gone.contains(&hosted(1)), "{gone:?}");
    }

    /// A placeholder given up for want of room (Failed) is let go like any image once old, so the
    /// pane asks for it again.
    #[test]
    fn an_abandoned_picture_can_be_asked_again() {
        let mut pics = TeamsPictures::default();
        fill_the_budget(&mut pics, Shown::Failed);
        assert!(pics.image(&hosted(0)).is_none(), "let go");
        let (gone, _) = pics.take_let_go();
        assert!(gone.contains(&hosted(0)), "left to be asked again: {gone:?}");
    }

    /// Past the most let go remembered, the oldest are forgotten, and the pane is told some were
    /// (it asks again for every message's missing pictures).
    #[test]
    fn past_the_most_let_go_the_oldest_are_forgotten_and_said_so() {
        let mut pics = TeamsPictures::default();
        for i in 0..LET_GO_MAX + 3 {
            pics.let_go_push(hosted(i));
        }
        let (gone, lost) = pics.take_let_go();
        assert_eq!(gone.len(), LET_GO_MAX);
        assert_eq!(gone.first(), Some(&hosted(3)), "the oldest forgotten, the newest kept");
        assert!(lost);
        let (gone, lost) = pics.take_let_go();
        assert!(gone.is_empty() && !lost);
    }
}
