// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The contact form's picture (upstream issue #307): chosen from a file, shrunk to what a card
//! keeps; the browser's picker answers later, with the file's bytes.

use super::*;

impl MailApp {
    /// The picture file `name` as the contact's being edited, shrunk to what a card keeps.
    pub(crate) fn contact_picture_picked(&mut self, name: &str, data: &[u8]) {
        let picture = crate::pim_dialogs::picture_for_contact(data);
        let Some(Dialog::Contact(f)) = self.ui.dialog.as_mut() else { return };
        match picture {
            Some(p) => {
                f.photo = Some(p.into());
                f.photo_changed = true;
            }
            None => self.session.notice(tf!("{name} can't be a contact's picture: it isn't a picture Quatrelle can read", name = name), true),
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
