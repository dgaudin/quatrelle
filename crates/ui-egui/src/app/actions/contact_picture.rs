// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The contact form's picture (upstream issue #307): chosen from a file, shrunk to what a card
//! keeps; the browser's picker answers later, with the file's bytes. The picture is hostile
//! input: it is read and decoded off the window's thread, within limits and behind
//! `catch_unwind`, and its answer is applied only while the form it was asked for is still open
//! (the main window's dialog, or one of the contacts' windows: several can be open). A form's
//! header shows its picture (a card's own too, from its server or a file) made the same way, once
//! for each picture.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use super::*;

/// Where a picture chosen for a contact comes from.
enum PictureSource {
    /// A file chosen in the system's dialog: read in the work, never in the window.
    File(PathBuf),
    /// The browser picker's bytes.
    Bytes(Arc<[u8]>),
}

/// A picture asked for a contact's form, made on the pictures lane: the form it's for (the main window's dialog, or the contact's window `Some(number)`), the work's
/// answer (the file's name, the picture Quatrelle made of it or `None`) and its stop flag.
pub(crate) struct PictureAsk {
    window: Option<u64>,
    answer: Receiver<(String, Option<Vec<u8>>)>,
    cancelled: Arc<AtomicBool>,
}

impl PictureAsk {
    fn stop(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl MailApp {
    /// The browser picker's `data` as the contact being edited's picture (the browser draws one
    /// window: the form is the main window's dialog).
    pub(crate) fn contact_picture_picked(&mut self, name: &str, data: &[u8]) {
        self.ask_contact_picture(name.to_string(), PictureSource::Bytes(Arc::from(data)), None);
    }

    /// The file `path` chosen as the picture of the contact in the main window's dialog, or in
    /// the window `window`.
    pub(crate) fn contact_picture_file(&mut self, path: PathBuf, window: Option<u64>) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.ask_contact_picture(name, PictureSource::File(path), window);
    }

    /// Have `src` made into the picture of the contact form `window` (`None`: the main window's
    /// dialog): the work goes to the pictures lane, which reads the file (capped) and decodes
    /// within limits and behind `catch_unwind`; its answer comes back with the request. A newer
    /// one for the same form takes its place. Without a thread (the browser, a lane that couldn't
    /// start), the work runs in line — still through the same bounded decoder.
    fn ask_contact_picture(&mut self, name: String, src: PictureSource, window: Option<u64>) {
        self.picture_asks.retain(|a| {
            let same = a.window == window;
            if same {
                a.stop();
            }
            !same
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.picture_asks.push(PictureAsk { window, answer: rx, cancelled: cancelled.clone() });
        let work = crate::Work {
            run: Box::new(move || {
                let data: Option<Arc<[u8]>> = match &src {
                    PictureSource::File(p) => read_capped(p, 30 << 20).map(Arc::from),
                    PictureSource::Bytes(b) => (b.len() <= 30 << 20).then(|| b.clone()),
                };
                let picture = data.and_then(|d| crate::pim_dialogs::picture_for_contact(&d));
                let _ = tx.send((name, picture));
            }),
            cancelled,
            first: true,
        };
        if let Err(work) = self.services.background(crate::Lane::Pictures, work) {
            (work.run)();
        }
    }

    /// The contact form put in the main window's dialog moved to the window `w`: what it asked
    /// for goes there with it.
    pub(crate) fn contact_picture_moved(&mut self, w: u64) {
        for a in self.picture_asks.iter_mut().filter(|a| a.window.is_none()) {
            a.window = Some(w);
        }
    }

    /// The pictures lane's answers, each applied to the contact form it was asked for while that
    /// form is still open: a form closed between the asking and the answer gets nothing (another
    /// opened in its place neither), and the work still waiting is told to stop.
    pub(crate) fn take_picture_in(&mut self) {
        for ask in std::mem::take(&mut self.picture_asks) {
            if self.contact_form_mut(ask.window).is_none() {
                // The form closed while its picture was being read: the work stops, its answer drops.
                ask.stop();
                continue;
            }
            let (name, picture) = match ask.answer.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => {
                    self.picture_asks.push(ask);
                    continue;
                }
                Err(TryRecvError::Disconnected) => continue,
            };
            match picture {
                Some(p) => {
                    if let Some(f) = self.contact_form_mut(ask.window) {
                        f.photo = Some(p.into());
                        f.photo_changed = true;
                    }
                }
                None => self.session.notice(tf!("{name} can't be a contact's picture: it isn't a picture Quatrelle can read", name = name), true),
            }
        }
    }

    /// The contact form in the main window's dialog (`None`), or in the window `Some(w)`.
    pub(crate) fn contact_form_mut(&mut self, window: Option<u64>) -> Option<&mut crate::pim_dialogs::ContactForm> {
        match window {
            None => match self.ui.dialog.as_mut() {
                Some(Dialog::Contact(f)) => Some(f),
                _ => None,
            },
            Some(w) => self.ui.item_windows.iter_mut().find(|x| x.id == w).and_then(|x| x.contact_mut()),
        }
    }
}

impl MailApp {
    /// The header pictures of the contact forms open (the main window's dialog, the contacts'
    /// windows), made on the pictures lane from each form's bytes (a card's come from its server
    /// or a file, and may say a huge picture): asked for once for each picture, its answer taken
    /// when it comes, and let go once no form open shows it. Without a thread (the browser, a
    /// lane that couldn't start), the work runs in line, through the same bounded decoder. Every
    /// frame.
    pub(crate) fn contact_header_photo(&mut self, ctx: &egui::Context) {
        let main = match self.ui.dialog.as_ref() {
            Some(Dialog::Contact(f)) => f.photo.clone(),
            _ => None,
        };
        let mut wanted: Vec<Arc<[u8]>> = Vec::new();
        for photo in main.into_iter().chain(self.ui.item_windows.iter().filter_map(|w| w.contact().and_then(|f| f.photo.clone()))) {
            if !wanted.contains(&photo) {
                wanted.push(photo);
            }
        }
        crate::pim_dialogs::keep_header_photos(ctx, &wanted);
        self.header_photos.retain(|ask| {
            let keep = wanted.contains(&ask.bytes);
            if !keep {
                ask.cancelled.store(true, Ordering::Relaxed);
            }
            keep
        });
        for photo in wanted {
            if !crate::pim_dialogs::header_photo_made(ctx, &photo) && !self.header_photos.iter().any(|ask| ask.bytes == photo) {
                self.ask_header_photo(ctx, photo);
            }
        }
        let mut i = 0;
        while let Some(ask) = self.header_photos.get(i) {
            let pixels = match ask.answer.try_recv() {
                Ok(pixels) => pixels,
                Err(TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                // The work ended without an answer: the initials stay.
                Err(TryRecvError::Disconnected) => None,
            };
            let ask = self.header_photos.remove(i);
            let texture = pixels.map(|(image, options)| ctx.load_texture("contact-form-photo", image, options));
            crate::pim_dialogs::keep_header_photo(ctx, ask.bytes, texture);
        }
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
        self.header_photos.push(crate::pim_dialogs::HeaderPhotoAsk { bytes: photo, answer: rx, cancelled });
        if let Err(work) = self.services.background(crate::Lane::Pictures, work) {
            (work.run)();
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
