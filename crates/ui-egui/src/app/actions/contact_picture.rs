// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The contact form's picture (upstream issue #307): chosen from a file, shrunk to what a card
//! keeps; the browser's picker answers later, with the file's bytes. The picture is hostile
//! input: it is read and decoded off the window's thread, within limits and behind
//! `catch_unwind`, and its answer is applied only while the form it was asked for is still open.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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

/// A file on disk, at most `max` bytes: never more read than `max` and a byte.
pub(super) fn read_capped(p: &std::path::Path, max: usize) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut out = Vec::new();
    std::fs::File::open(p).ok()?.take(max as u64 + 1).read_to_end(&mut out).ok()?;
    (out.len() <= max).then_some(out)
}
