// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The contact form's picture (upstream issue #307): chosen from a file, shrunk to what a card
//! keeps; the browser's picker answers later, with the file's bytes. The picture is hostile
//! input: it is read and decoded off the window's thread, within limits and behind
//! `catch_unwind`, and its answer is applied only while the form it was asked for is still open.
//! The form's header shows its picture (a card's own too, from its server or a file) made the
//! same way, once for each picture.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;

use super::*;

/// Where a picture chosen for a contact comes from.
enum PictureSource {
    /// A file chosen in the system's dialog: read in the work, never in the window.
    File(PathBuf),
    /// The browser picker's bytes.
    Bytes(Arc<[u8]>),
}

impl MailApp {
    /// The browser picker's `data` as the contact being edited's picture.
    pub(crate) fn contact_picture_picked(&mut self, name: &str, data: &[u8]) {
        self.ask_contact_picture(name.to_string(), PictureSource::Bytes(Arc::from(data)));
    }

    /// The file `path` chosen as the contact being edited's picture.
    pub(crate) fn contact_picture_file(&mut self, path: PathBuf) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.ask_contact_picture(name, PictureSource::File(path));
    }

    /// Have `src` made into the contact being edited's picture: the work goes to the pictures
    /// lane, which reads the file (capped) and decodes within limits and behind `catch_unwind`;
    /// its answer comes back through `picture_in`. Without a thread (the browser, a lane that
    /// couldn't start), the work runs in line — still through the same bounded decoder.
    fn ask_contact_picture(&mut self, name: String, src: PictureSource) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.picture_in = Some(rx);
        self.picture_req += 1;
        let req = self.picture_req;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.picture_cancel = Some(cancelled.clone());
        let work = crate::Work {
            run: Box::new(move || {
                let data: Option<Arc<[u8]>> = match &src {
                    PictureSource::File(p) => read_capped(p, 30 << 20).map(Arc::from),
                    PictureSource::Bytes(b) => (b.len() <= 30 << 20).then(|| b.clone()),
                };
                let picture = data.and_then(|d| crate::pim_dialogs::picture_for_contact(&d));
                let _ = tx.send((req, name, picture));
            }),
            cancelled,
            first: true,
        };
        if let Err(work) = self.services.background(crate::Lane::Pictures, work) {
            (work.run)();
        }
    }

    /// The pictures lane's answers, applied to the contact form while it is still the one asked
    /// (the same request): a form closed or replaced between the asking and the answer gets
    /// nothing, and the work still waiting is told to stop.
    pub(crate) fn take_picture_in(&mut self) {
        let Some(rx) = self.picture_in.take() else { return };
        let mut answers = Vec::new();
        while let Ok(answer) = rx.try_recv() {
            answers.push(answer);
        }
        self.picture_in = Some(rx);
        if !matches!(self.ui.dialog.as_ref(), Some(Dialog::Contact(_))) {
            // The form closed while its picture was being read: the work stops, its answers drop.
            if let Some(cancelled) = self.picture_cancel.take() {
                cancelled.store(true, Ordering::Relaxed);
            }
            self.picture_req += 1;
            return;
        }
        for (req, name, picture) in answers {
            if req != self.picture_req {
                continue;
            }
            match picture {
                Some(p) => {
                    if let Some(Dialog::Contact(f)) = self.ui.dialog.as_mut() {
                        f.photo = Some(p.into());
                        f.photo_changed = true;
                    }
                }
                None => self.session.notice(tf!("{name} can't be a contact's picture: it isn't a picture Quatrelle can read", name = name), true),
            }
        }
    }
}

impl MailApp {
    /// The contact form's header picture, made on the pictures lane from the form's bytes (a
    /// card's come from its server or a file, and may say a huge picture): asked for once for
    /// each picture, its answer taken when it comes, and let go when the form closes or its
    /// picture goes. Without a thread (the browser, a lane that couldn't start), the work runs in
    /// line, through the same bounded decoder. Every frame.
    pub(crate) fn contact_header_photo(&mut self, ctx: &egui::Context) {
        let photo = match self.ui.dialog.as_ref() {
            Some(Dialog::Contact(f)) => f.photo.clone(),
            _ => None,
        };
        let Some(photo) = photo else {
            self.stop_header_photo();
            crate::pim_dialogs::forget_header_photo(ctx);
            return;
        };
        if crate::pim_dialogs::header_photo_made(ctx, &photo) {
            return;
        }
        if self.header_photo.as_ref().is_none_or(|ask| ask.bytes != photo) {
            self.stop_header_photo();
            self.ask_header_photo(ctx, photo.clone());
        }
        let Some(ask) = self.header_photo.as_ref() else { return };
        let pixels = match ask.answer.try_recv() {
            Ok(pixels) => pixels,
            Err(TryRecvError::Empty) => return,
            // The work ended without an answer: the initials stay.
            Err(TryRecvError::Disconnected) => None,
        };
        let texture = pixels.map(|(image, options)| ctx.load_texture("contact-form-photo", image, options));
        crate::pim_dialogs::keep_header_photo(ctx, photo, texture);
        self.header_photo = None;
    }

    /// Have the header's picture made from `photo` on the pictures lane (first: the form is in
    /// front of the user), or in line without one.
    fn ask_header_photo(&mut self, ctx: &egui::Context, photo: Arc<[u8]>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let limit = ctx.input(|i| i.max_texture_side).try_into().unwrap_or(u32::MAX);
        let bytes = photo.clone();
        let work = crate::Work {
            run: Box::new(move || {
                let _ = tx.send(crate::pim_dialogs::header_pixels(&bytes, limit));
            }),
            cancelled: cancelled.clone(),
            first: true,
        };
        self.header_photo = Some(crate::pim_dialogs::HeaderPhotoAsk { bytes: photo, answer: rx, cancelled });
        if let Err(work) = self.services.background(crate::Lane::Pictures, work) {
            (work.run)();
        }
    }

    /// The header picture's work, if any, told to stop: its answer is no longer wanted.
    fn stop_header_photo(&mut self) {
        if let Some(ask) = self.header_photo.take() {
            ask.cancelled.store(true, Ordering::Relaxed);
        }
    }
}

/// A file on disk, at most `max` bytes: never more read than `max` and a byte.
pub(super) fn read_capped(p: &std::path::Path, max: usize) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut out = Vec::new();
    std::fs::File::open(p).ok()?.take(max as u64 + 1).read_to_end(&mut out).ok()?;
    (out.len() <= max).then_some(out)
}
