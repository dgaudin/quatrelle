// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The pictures of the messages shown, as they're kept: attachment thumbnails, pictures inside
//! HTML mail (`cid:`, drawn where the HTML puts them: `pictures.rs`), a picture at the pane's
//! size and a PDF's pages (adapted from upstream 321bef2). A message's files are read and
//! taken out once, by one parse, and kept while it's open; each picture is then decoded a step
//! at a time. Before, a message with 36 pictures was read and parsed 36 times in one frame (2.6
//! seconds), and one with more than 64 did it again every frame.
//!
//! A message's work goes to the pictures lane's thread ([`Services::background`]), which asks
//! for a frame after each picture it decodes; where there are no threads (the browser, the
//! tests) it's done a step a frame instead. Results come back as pixels, and the window makes
//! textures of so many bytes a frame. A picture is made at about the pixels it covers
//! ([`Pictures::fitting`], `look/portraits.rs`'s sizes), and one far from what's in sight keeps
//! its room only, once its own size is known. What's kept is bounded: textures by [`BUDGET`] (the least
//! recently shown go first; those shown now never), results waiting by [`DONE_MAX`], files
//! taken out by [`SOURCES_MAX`]. Pictures are hostile input: a step that panics fails the rest
//! of its message's pictures and nothing else.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use quatrelle_engine::mime::{self, AttachmentInfo, AttachmentKind};
use quatrelle_engine::model::MessageKey;
use quatrelle_engine::store::Store;

use crate::look::portraits::{self, Place};
use crate::services::{Lane, Services, Work};
use crate::thumbs::{self, Fit, Fonts};

mod work;

use work::{Batch, Shared};

/// Most bytes of picture textures kept (RGBA).
pub(crate) const BUDGET: usize = 96 << 20;
/// Most bytes of textures made in one frame (at least one picture is, whatever its size).
const UPLOAD_PER_FRAME: usize = 8 << 20;
/// Most bytes of decoded pictures waiting for the window: the work waits past this.
const DONE_MAX: usize = 32 << 20;
/// Most bytes of a message's files kept taken out (also the most one read takes out).
const SOURCES_MAX: usize = 128 << 20;
/// Largest file taken out to be shown (the largest PDF drawn).
const MAX_EACH: usize = 40 << 20;
/// Most thumbnails asked of one message; its other chips show their kind's icon (a picture
/// opened, a `cid:` picture and a PDF's pages are always asked).
const MAX_PER_MESSAGE: usize = 200;
/// How often the window looks in on work given to a thread that's said nothing (so a lane
/// caught on cancelled work is seen to).
const LOOK_IN: Duration = Duration::from_secs(1);
/// Longest the work waits for the window to take what's decoded before it looks again (at
/// whether it was cancelled).
const ROOM_WAIT: Duration = Duration::from_millis(100);
/// Reads of a message that may leave a picture out (for room) before it's taken as not there.
const READS: u8 = 2;
/// Most pictures remembered (shown, failed or waiting).
const MAX_SLOTS: usize = 2048;
/// Narrowest a PDF page is drawn when there's no room for it wider.
const MIN_PAGE_PX: u32 = 200;
/// A picture opened big, when there's no room for it: as an HTML message shows one; and that one,
/// when there's none either.
const BODY_PX: u32 = 1200;
const SMALL_PX: u32 = 160;
/// A picture opened, at most, before it's shrunk to where it goes.
pub(crate) const OPENED_PX: u32 = 2048;
/// A PDF's page drawn for its chip, before it's shrunk to it: its lines are weighed, not lost.
const PDF_CHIP_PX: u32 = 260;

/// What a picture is wanted for, which sets its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Want {
    /// An attachment chip's thumbnail, so many pixels on a side.
    Thumb(u32),
    /// A picture inside an HTML message, at most so many pixels on a side (as it can be shown
    /// on this screen at the reading pane's zoom).
    Body(u32),
    /// A picture opened, in the reading pane or a dialog, at most so many pixels on a side.
    Big(u32),
    /// A PDF's first page, for its chip, so many pixels on a side.
    PdfFirst(u32),
    /// A PDF's page `n` (from 0), `px` pixels wide.
    PdfPage { n: usize, px: u32 },
}

impl Want {
    /// The same picture smaller, when there's no room for this one.
    fn smaller(self) -> Option<Want> {
        match self {
            Want::Big(px) if px > BODY_PX => Some(Want::Body(BODY_PX)),
            Want::Big(_) | Want::Body(_) => Some(Want::Thumb(SMALL_PX)),
            Want::PdfPage { n, px } if px / 2 >= MIN_PAGE_PX => Some(Want::PdfPage { n, px: px / 2 }),
            _ => None,
        }
    }

    /// Most pixels on a picture's side.
    fn max_side(self) -> u32 {
        match self {
            Want::Thumb(px) | Want::Body(px) | Want::Big(px) | Want::PdfFirst(px) | Want::PdfPage { px, .. } => px,
        }
    }

    /// A message's picture (inside it, or opened) at another size; the others stay as they are.
    fn at(self, px: u32) -> Want {
        match self {
            Want::Body(_) => Want::Body(px),
            Want::Big(_) => Want::Big(px),
            other => other,
        }
    }

    /// Shown big: decoded before the thumbnails waiting.
    fn first(self) -> bool {
        matches!(self, Want::Big(_) | Want::PdfPage { .. })
    }

    /// A chip's picture: one of so many a message has (the others were opened by the user).
    fn chip(self) -> bool {
        matches!(self, Want::Thumb(_) | Want::PdfFirst(_))
    }
}

/// A picture as far as it can be had now.
pub(crate) enum Got {
    /// Its texture, and its own size in pixels (the texture can be smaller: an HTML message
    /// lays a picture out at its own size).
    Ready(egui::TextureHandle, egui::Vec2),
    /// Being read or decoded: ask again next frame.
    Pending,
    /// Far from what's in sight and not kept, or nothing of it to see: its own size only.
    Unseen(egui::Vec2),
    /// Not a picture that can be shown.
    Failed,
}

impl Got {
    pub(crate) fn ready(self) -> Option<egui::TextureHandle> {
        match self {
            Got::Ready(t, _) => Some(t),
            Got::Pending | Got::Unseen(_) | Got::Failed => None,
        }
    }
}

type PicId = (MessageKey, usize, Want);

enum State {
    Ready(egui::TextureHandle, egui::Vec2),
    Pending,
    Failed,
    /// Decoded, but no room among the textures shown: a smaller one is shown meanwhile.
    Over,
}

struct Slot {
    state: State,
    /// Its texture's bytes (RGBA).
    bytes: usize,
    /// The frame it was last shown in, and last asked for in at this very size (another size of
    /// it is shown while the one asked is made).
    used: u64,
    asked: u64,
}

impl Slot {
    /// Its texture's longest side in pixels, once it has one.
    fn side(&self) -> Option<usize> {
        if let State::Ready(t, _) = &self.state { t.size().into_iter().max() } else { None }
    }
}

/// A decoded picture (or none), on its way to the window.
struct Done {
    key: MessageKey,
    index: usize,
    want: Want,
    /// Its pixels, how to draw them, and the picture's own size.
    image: Option<(egui::ColorImage, egui::TextureOptions, egui::Vec2)>,
    /// A PDF's page count.
    pages: Option<usize>,
}

impl Done {
    fn bytes(&self) -> usize {
        self.image.as_ref().map_or(0, |(i, _, _)| i.size[0].saturating_mul(i.size[1]).saturating_mul(4))
    }
}

/// A lock that outlives a panic elsewhere (what it guards is whole between steps).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A PDF page drawn: its own size is the one it was drawn at.
fn page(img: egui::ColorImage) -> (egui::ColorImage, egui::TextureOptions, egui::Vec2) {
    let own = egui::vec2(img.size[0] as f32, img.size[1] as f32);
    (img, egui::TextureOptions::LINEAR, own)
}

/// The pictures shown, kept as textures, and the work making them.
pub(crate) struct Pictures {
    slots: HashMap<PicId, Slot>,
    /// Frames ended so far: what `Slot::used` counts in.
    frame: u64,
    /// Bytes of the textures kept, and of those asked for this frame.
    bytes: usize,
    frame_bytes: usize,
    budget: usize,
    sources_max: usize,
    /// Asked for this frame, not given to a batch yet.
    wanted: Vec<PicId>,
    batches: Vec<Arc<Batch>>,
    shared: Arc<Shared>,
    /// The messages whose pictures were asked for this frame.
    touched: HashSet<MessageKey>,
    /// A PDF's page count, by (message, attachment).
    pages: HashMap<(MessageKey, usize), usize>,
    /// How wide a PDF's pages are asked at, in pixels, and since which frame.
    widths: HashMap<(MessageKey, usize), (u32, u64)>,
    /// How big a picture is itself, by (message, attachment), once it was decoded at any size.
    own: HashMap<(MessageKey, usize), egui::Vec2>,
    /// The open message's source, read already to show it ([`Pictures::give_source`]): its
    /// work's first read takes it rather than reading the cache again. Kept a frame.
    given: Option<(MessageKey, Arc<[u8]>)>,
    #[cfg(test)]
    pub(crate) panic_at: Option<usize>,
}

impl Default for Pictures {
    fn default() -> Pictures {
        Pictures {
            slots: HashMap::new(),
            frame: 0,
            bytes: 0,
            frame_bytes: 0,
            budget: BUDGET,
            sources_max: SOURCES_MAX,
            wanted: Vec::new(),
            batches: Vec::new(),
            shared: Arc::default(),
            touched: HashSet::new(),
            pages: HashMap::new(),
            widths: HashMap::new(),
            own: HashMap::new(),
            given: None,
            #[cfg(test)]
            panic_at: None,
        }
    }
}

impl Pictures {
    /// Attachment `index` of a message, for `want`; the caller draws the kind's icon (or a
    /// spinner) until it's ready. Asked again each frame it's shown.
    pub(crate) fn get(&mut self, key: &MessageKey, index: usize, want: Want) -> Got {
        self.touch(key);
        let id = (key.clone(), index, want);
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.asked = self.frame;
            if slot.used != self.frame {
                slot.used = self.frame;
                self.frame_bytes = self.frame_bytes.saturating_add(slot.bytes);
            }
            return match &slot.state {
                State::Ready(t, own) => Got::Ready(t.clone(), *own),
                State::Pending => Got::Pending,
                State::Failed => Got::Failed,
                State::Over => self.smaller(key, index, want),
            };
        }
        // The textures shown this frame fill the budget: a smaller one, or none.
        if self.frame_bytes >= self.budget {
            return self.smaller(key, index, want);
        }
        // (Those of a screen it's no longer on, at another scale, don't count.)
        let same = |w: &Want| w.chip() && w.max_side() == want.max_side();
        if want.chip() && self.slots.keys().filter(|(k, _, w)| k == key && same(w)).count() >= MAX_PER_MESSAGE {
            return Got::Failed;
        }
        if let Want::PdfPage { n, px } = want {
            self.drop_other_widths(key, index, n, px);
        }
        self.slots.insert(id.clone(), Slot { state: State::Pending, bytes: 0, used: self.frame, asked: self.frame });
        self.wanted.push(id);
        Got::Pending
    }

    /// The message's pictures are shown this frame.
    fn touch(&mut self, key: &MessageKey) {
        if !self.touched.contains(key) {
            self.touched.insert(key.clone());
        }
    }

    /// Picture `index` of a message (`want`: inside it, or opened, at most so big), made at about
    /// the pixels it covers where it goes (`place`, from its own size; `None` when there's nothing
    /// of it to see). Its first decoding says how big it is; until the size it needs is made, the
    /// biggest there is of it is shown.
    pub(crate) fn fitting(
        &mut self,
        ctx: &egui::Context,
        key: &MessageKey,
        index: usize,
        want: Want,
        place: impl FnOnce(egui::Vec2) -> Option<Place>,
    ) -> Got {
        let most = want.max_side();
        let Some(own) = self.own.get(&(key.clone(), index)).copied() else {
            return self.get(key, index, want.at(portraits::first(most)));
        };
        let px = match place(own) {
            Some(p) if p.near => portraits::sized(ctx, own, most, p.at),
            seen => {
                self.touch(key);
                let kept = seen.and_then(|_| self.standing(key, index, 0, false));
                return kept.map_or(Got::Unseen(own), |t| Got::Ready(t, own));
            }
        };
        let got = self.get(key, index, want.at(px));
        // As many pixels as it needs, or as it has.
        let enough = (own.max_elem().min(px as f32) as usize).saturating_sub(1);
        let least = match &got {
            Got::Failed => return got,
            Got::Ready(t, _) => {
                let side = t.size().into_iter().max().unwrap_or(0);
                if side >= enough {
                    return got;
                }
                side
            }
            // Not its chip's few pixels, spread.
            _ => enough.min(SMALL_PX as usize),
        };
        self.standing(key, index, least, true).map_or(got, |t| Got::Ready(t, own))
    }

    /// The biggest texture kept of picture `index`, at least `least` pixels on its longest side;
    /// counted as shown this frame when it `counts`.
    fn standing(&mut self, key: &MessageKey, index: usize, least: usize, counts: bool) -> Option<egui::TextureHandle> {
        let picture = |w: &Want| matches!(w, Want::Thumb(_) | Want::Body(_) | Want::Big(_));
        self.kept(key, index, picture, least, counts)
    }

    fn kept(&mut self, key: &MessageKey, index: usize, is: impl Fn(&Want) -> bool, least: usize, counts: bool) -> Option<egui::TextureHandle> {
        let slot = self
            .slots
            .iter_mut()
            .filter(|((k, i, w), s)| *i == index && is(w) && s.side().is_some_and(|side| side >= least) && k == key)
            .map(|(_, s)| s)
            .max_by_key(|s| s.side())?;
        if counts && slot.used != self.frame {
            slot.used = self.frame;
            self.frame_bytes = self.frame_bytes.saturating_add(slot.bytes);
        }
        if let State::Ready(t, _) = &slot.state { Some(t.clone()) } else { None }
    }

    /// A PDF's page `n`, `px` pixels wide: at the width it last had until it's made, and while
    /// that width changes from a frame to the next (a window being resized).
    pub(crate) fn page(&mut self, ctx: &egui::Context, key: &MessageKey, index: usize, n: usize, px: u32) -> Got {
        let frame = self.frame;
        let width = self.widths.entry((key.clone(), index)).or_insert((px, frame));
        if width.0 != px {
            *width = (px, frame);
        }
        let settled = width.1 < frame;
        let same = |w: &Want| matches!(w, Want::PdfPage { n: m, .. } if *m == n);
        if !settled && let Some(t) = self.kept(key, index, same, 0, true) {
            self.touch(key);
            ctx.request_repaint();
            let own = t.size_vec2();
            return Got::Ready(t, own);
        }
        let got = self.get(key, index, Want::PdfPage { n, px });
        if !matches!(got, Got::Pending) {
            return got;
        }
        self.kept(key, index, same, 0, true).map_or(Got::Pending, |t| {
            let own = t.size_vec2();
            Got::Ready(t, own)
        })
    }

    /// The same picture smaller, when there's no room for this one. With none smaller, a chip
    /// shows its kind's icon; a picture opened waits (it's asked again next frame, when there
    /// may be room) rather than read as one that can't be shown.
    fn smaller(&mut self, key: &MessageKey, index: usize, want: Want) -> Got {
        let got = match want.smaller() {
            Some(w) => self.get(key, index, w),
            None => Got::Failed,
        };
        match got {
            Got::Failed if !want.chip() => Got::Pending,
            got => got,
        }
    }

    /// A PDF's page asked at a new width: the page at other widths isn't decoded any more, and the
    /// last one shown alone is kept, until this one is made ([`Pictures::land`]): a window being
    /// resized doesn't keep (or make) a page for each width it goes through.
    fn drop_other_widths(&mut self, key: &MessageKey, index: usize, n: usize, px: u32) {
        let other = |(k, i, w): &PicId| matches!(w, Want::PdfPage { n: m, px: q } if *m == n && *q != px) && *i == index && k == key;
        let last = self.slots.iter().filter(|(id, s)| other(id) && s.side().is_some()).map(|(_, s)| s.used).max();
        self.drop_slots(key, index, |id, s| other(id) && (s.side().is_none() || Some(s.used) != last));
    }

    /// The slots `gone` says let go, with what waits in the queue of `key`'s work for them.
    fn drop_slots(&mut self, key: &MessageKey, index: usize, gone: impl Fn(&PicId, &Slot) -> bool) {
        let mut dropped: Vec<Want> = Vec::new();
        let mut freed = 0usize;
        self.slots.retain(|id, s| {
            let go = gone(id, s);
            if go {
                dropped.push(id.2);
                freed = freed.saturating_add(s.bytes);
            }
            !go
        });
        self.bytes = self.bytes.saturating_sub(freed);
        if !dropped.is_empty()
            && let Some(b) = self.batches.iter().find(|b| b.key == *key)
        {
            lock(&b.queue).retain(|(i, w)| !(*i == index && dropped.contains(w)));
        }
    }

    /// How many pages a PDF attachment has, once one was drawn.
    pub(crate) fn pages(&self, key: &MessageKey, index: usize) -> Option<usize> {
        self.pages.get(&(key.clone(), index)).copied()
    }

    /// A file of a message as taken out for its pictures, while it's kept: Copy picture takes it
    /// from here rather than reading the message again.
    pub(crate) fn source(&self, key: &MessageKey, index: usize) -> Option<Arc<Vec<u8>>> {
        lock(&self.shared.sources).map.get(&(key.clone(), index)).cloned()
    }

    /// Once a frame, after drawing: start the pictures asked for, take one step of the work,
    /// make textures of what's decoded and let go of what isn't shown. `open` is the message
    /// in the reading pane and its attachments: its work goes on while it stays open (whether
    /// or not its pictures were drawn this frame); another message's stops when it isn't shown.
    /// The work goes to the pictures lane where `services` has one, a step a frame here otherwise.
    /// `held`: the source of an open message not kept here, which its work reads when the
    /// cache has nothing of it.
    pub(crate) fn end_frame(
        &mut self,
        ctx: &egui::Context,
        store: Option<&Store>,
        open: Option<(&MessageKey, &[AttachmentInfo])>,
        held: &dyn Fn(&MessageKey) -> Option<Arc<[u8]>>,
        fonts: &Fonts,
        services: &mut dyn Services,
    ) {
        let open_key = open.map(|(k, _)| k);
        let shown = |k: &MessageKey, touched: &HashSet<MessageKey>| open_key == Some(k) || touched.contains(k);
        // Work for a message no longer shown stops, and its pictures waiting (or failed, whether
        // or not its work had ended) are forgotten: opened again, it tries them again.
        let mut stopped = false;
        self.batches.retain(|b| {
            let keep = shown(&b.key, &self.touched) && !b.cancelled.load(Ordering::Relaxed);
            if !keep {
                b.cancelled.store(true, Ordering::Relaxed);
                stopped = true;
            }
            keep
        });
        if stopped {
            // Work waiting for room sees it was cancelled.
            self.shared.room.notify_all();
        }
        self.slots.retain(|(k, _, _), s| !matches!(s.state, State::Pending | State::Failed) || shown(k, &self.touched));
        lock(&self.shared.sources).remove_if(|k| !shown(k, &self.touched));
        if self.pages.len() > MAX_SLOTS {
            self.pages.retain(|(k, _), _| shown(k, &self.touched));
        }
        if self.widths.len() > MAX_SLOTS {
            self.widths.retain(|(k, _), _| shown(k, &self.touched));
        }
        if self.own.len() > MAX_SLOTS {
            self.own.retain(|(k, _), _| shown(k, &self.touched));
        }
        for b in self.start(ctx, store, open, held, fonts) {
            let work = Work {
                run: Box::new({
                    let (b, shared, ctx) = (b.clone(), self.shared.clone(), ctx.clone());
                    move || b.run(shared, ctx)
                }),
                cancelled: b.cancelled.clone(),
                first: lock(&b.queue).front().is_some_and(|(_, w)| w.first()),
            };
            if services.background(Lane::Pictures, work).is_err() {
                b.inline.store(true, Ordering::Relaxed);
            }
        }
        // One step of the oldest message's work done here.
        if let Some(b) = self.batches.iter().find(|b| b.inline.load(Ordering::Relaxed)) {
            self.shared.stats.inline.fetch_add(1, Ordering::Relaxed);
            b.step(&self.shared);
        }
        self.batches.retain(|b| !b.ended.load(Ordering::Relaxed));
        self.upload(ctx);
        // Pictures too big for the room left are tried again when next asked.
        let frame = self.frame;
        self.slots.retain(|_, s| !(matches!(s.state, State::Over) && s.used < frame));
        self.evict_to(self.budget);
        if self.batches.iter().any(|b| b.inline.load(Ordering::Relaxed)) || !lock(&self.shared.out).queue.is_empty() {
            ctx.request_repaint();
        } else if !self.batches.is_empty() {
            // On a thread, which asks for a frame as it makes each picture; looked in on now
            // and then (the lane may be caught on cancelled work).
            services.has_background();
            ctx.request_repaint_after(LOOK_IN);
        }
        self.frame = self.frame.wrapping_add(1);
        self.frame_bytes = 0;
        self.touched.clear();
        self.given = None;
    }

    /// The source of the message just shown, read to show it (on the reading lane): the work
    /// that takes its pictures out starts from it (this frame) instead of reading it again
    /// (from upstream a75755e).
    pub(crate) fn give_source(&mut self, key: &MessageKey, raw: Arc<[u8]>) {
        self.given = Some((key.clone(), raw));
    }

    /// The pictures asked for this frame go to their message's batch (a new one for a message
    /// with none running); the new batches.
    fn start(
        &mut self,
        ctx: &egui::Context,
        store: Option<&Store>,
        open: Option<(&MessageKey, &[AttachmentInfo])>,
        held: &dyn Fn(&MessageKey) -> Option<Arc<[u8]>>,
        fonts: &Fonts,
    ) -> Vec<Arc<Batch>> {
        let mut new = Vec::new();
        if self.wanted.is_empty() {
            return new;
        }
        let limit = ctx.input(|i| i.max_texture_side).try_into().unwrap_or(u32::MAX);
        for (key, index, want) in std::mem::take(&mut self.wanted) {
            if let Some(b) = self.batches.iter().find(|b| b.key == key && !b.ended.load(Ordering::Relaxed)) {
                let mut q = lock(&b.queue);
                // (Its queue may have run out since, on its thread: then a new batch.)
                if !b.ended.load(Ordering::Relaxed) {
                    if want.first() {
                        q.push_front((index, want))
                    } else {
                        q.push_back((index, want))
                    }
                    continue;
                }
            }
            let Some(store) = store else {
                if let Some(s) = self.slots.get_mut(&(key, index, want)) {
                    s.state = State::Failed;
                }
                continue;
            };
            let also = match open {
                Some((k, files)) if *k == key => files
                    .iter()
                    .filter(|a| matches!(a.kind(), AttachmentKind::Image | AttachmentKind::Pdf))
                    .map(|a| a.index)
                    .take(MAX_PER_MESSAGE)
                    .collect(),
                _ => Vec::new(),
            };
            let given = self.given.take_if(|(k, _)| *k == key).map(|(_, raw)| raw);
            let held = held(&key);
            let batch = Arc::new(Batch {
                key,
                store: store.clone(),
                given: Mutex::new(given),
                held,
                queue: Mutex::new(VecDeque::from([(index, want)])),
                also,
                tried: Mutex::new(HashMap::new()),
                sources_max: self.sources_max,
                cancelled: Arc::new(AtomicBool::new(false)),
                ended: AtomicBool::new(false),
                inline: AtomicBool::new(false),
                broken: AtomicBool::new(false),
                limit,
                fonts: fonts.clone(),
                #[cfg(test)]
                panic_at: self.panic_at,
            });
            self.batches.push(batch.clone());
            new.push(batch);
        }
        new
    }

    /// Textures of the pictures decoded: so many bytes a frame, at least one.
    fn upload(&mut self, ctx: &egui::Context) {
        let mut made = 0usize;
        let mut count = 0usize;
        loop {
            let done = {
                let mut out = lock(&self.shared.out);
                let Some(bytes) = out.queue.front().map(Done::bytes) else { break };
                if count > 0 && made.saturating_add(bytes) > UPLOAD_PER_FRAME {
                    break;
                }
                out.bytes = out.bytes.saturating_sub(bytes);
                made = made.saturating_add(bytes);
                count += 1;
                match out.queue.pop_front() {
                    Some(d) => d,
                    None => break,
                }
            };
            self.land(ctx, done);
        }
        if count > 0 {
            self.shared.room.notify_all();
        }
    }

    fn land(&mut self, ctx: &egui::Context, done: Done) {
        let bytes = done.bytes();
        if let Some(n) = done.pages {
            self.pages.insert((done.key.clone(), done.index), n);
        }
        let name = format!("picture-{}-{}-{:?}", done.key.to_id(), done.index, done.want);
        let id = (done.key, done.index, done.want);
        // Forgotten meanwhile (its message closed): nothing to do.
        if !self.slots.get(&id).is_some_and(|s| matches!(s.state, State::Pending)) {
            return;
        }
        if let Some((_, _, own)) = &done.image
            && !matches!(done.want, Want::PdfFirst(_) | Want::PdfPage { .. })
        {
            self.own.insert((id.0.clone(), id.1), *own);
        }
        let state = match done.image {
            None => State::Failed,
            // Bigger than all the room there is: nothing is let go for it.
            Some(_) if bytes > self.budget => State::Over,
            Some((image, options, own)) => {
                // What was shown until it was made isn't needed any more: a bigger one of the
                // same picture, a page at another width.
                let (frame, (key, index, want)) = (self.frame, id.clone());
                self.drop_slots(&key, index, |(k, i, w), s| {
                    let instead = match (want, w) {
                        (Want::PdfPage { n, px }, Want::PdfPage { n: m, px: q }) => n == *m && px != *q,
                        (Want::Body(px) | Want::Big(px), Want::Body(q) | Want::Big(q)) => *q > px,
                        _ => false,
                    };
                    instead && s.side().is_some() && s.asked != frame && *i == index && *k == key
                });
                // Room is made among the textures not shown this frame.
                self.evict_to(self.budget.saturating_sub(bytes));
                if self.bytes.saturating_add(bytes) > self.budget {
                    State::Over
                } else {
                    self.bytes = self.bytes.saturating_add(bytes);
                    State::Ready(ctx.load_texture(name, image, options), own)
                }
            }
        };
        if let Some(slot) = self.slots.get_mut(&id) {
            if matches!(state, State::Ready(..)) {
                slot.bytes = bytes;
            }
            slot.state = state;
        }
    }

    /// Let go of the textures least recently shown (never one shown this frame) until at most
    /// `target` bytes are kept, and of the oldest pictures remembered past [`MAX_SLOTS`].
    fn evict_to(&mut self, target: usize) {
        let frame = self.frame;
        while self.bytes > target {
            let oldest = self
                .slots
                .iter()
                .filter(|(_, s)| matches!(s.state, State::Ready(..)) && s.used < frame)
                .min_by_key(|(_, s)| s.used)
                .map(|(id, _)| id.clone());
            let Some(id) = oldest else { break };
            if let Some(s) = self.slots.remove(&id) {
                self.bytes = self.bytes.saturating_sub(s.bytes);
            }
        }
        while self.slots.len() > MAX_SLOTS {
            let oldest = self.slots.iter().filter(|(_, s)| s.used < frame).min_by_key(|(_, s)| s.used).map(|(id, _)| id.clone());
            let Some(id) = oldest else { break };
            if let Some(s) = self.slots.remove(&id) {
                self.bytes = self.bytes.saturating_sub(s.bytes);
            }
        }
    }
}

#[cfg(test)]
impl Pictures {
    /// Messages read for their files, and pictures decoded, so far.
    pub(crate) fn counts(&self) -> (usize, usize) {
        (self.shared.stats.extractions.load(Ordering::Relaxed), self.shared.stats.decodes.load(Ordering::Relaxed))
    }

    /// Messages read from the cache for their files.
    pub(crate) fn reads(&self) -> usize {
        self.shared.stats.reads.load(Ordering::Relaxed)
    }

    /// Steps done on the window's thread, and frames asked for by work on a thread.
    pub(crate) fn steps(&self) -> (usize, usize) {
        (self.shared.stats.inline.load(Ordering::Relaxed), self.shared.stats.wakes.load(Ordering::Relaxed))
    }

    /// The pictures decoded and waiting for the window, in the order they were made.
    pub(crate) fn waiting(&self) -> Vec<(usize, Want)> {
        lock(&self.shared.out).queue.iter().map(|d| (d.index, d.want)).collect()
    }

    /// Bytes of the textures kept.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
    }

    /// For the batches started from now on.
    pub(crate) fn set_sources_max(&mut self, max: usize) {
        self.sources_max = max;
    }

    /// Pictures remembered of a message, and those of them ready and shown last frame.
    pub(crate) fn of(&self, key: &MessageKey) -> (usize, usize) {
        let last = self.frame.wrapping_sub(1);
        let mine = || self.slots.iter().filter(|((k, _, _), _)| k == key);
        (mine().count(), mine().filter(|(_, s)| matches!(s.state, State::Ready(..)) && s.used == last).count())
    }

    /// Whether picture `index`, opened, was shown last frame.
    pub(crate) fn shown_big(&self, key: &MessageKey, index: usize) -> bool {
        let last = self.frame.wrapping_sub(1);
        self.slots.iter().any(|((k, i, w), s)| k == key && *i == index && matches!(w, Want::Big(_)) && s.side().is_some() && s.used == last)
    }

    /// The pictures ready, and the work running.
    pub(crate) fn ready(&self) -> usize {
        self.slots.values().filter(|s| matches!(s.state, State::Ready(..))).count()
    }

    pub(crate) fn working(&self) -> usize {
        self.batches.len()
    }
}
