// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What a message is beyond a note, as Outlook keeps it: the reverse of what the import reads
//! (`pst/protected.rs`).
//!
//! Signed and encrypted mail is Exchange's own form of it ([`crate::exchange::protected`]).
//!
//! A report (RFC 6522: a bounce, a read receipt) is a note: its text is what it says. As
//! `REPORT.IPM.Note.NDR` it would need a recipient, with properties of its own, for each address it
//! is about (MS-OXCMAIL 2.2.3.7), or Outlook would take whoever it came to for them.
//! Its status and the message it returns are among its files, and its header block says
//! `multipart/report`, which the import makes it again.

use super::files::File;
use super::*;

/// A signed or encrypted message as Outlook keeps it.
pub(super) struct Protected {
    pub(super) class: &'static str,
    /// Its `smime.p7m`.
    pub(super) file: File,
    pub(super) body: String,
    pub(super) html: Option<String>,
}

/// `raw` (parsed as `p`) as Outlook keeps it when it is signed or encrypted as a whole.
pub(super) fn protected(raw: &[u8], p: &mime::Parsed) -> Option<Protected> {
    let crate::exchange::protected::Protected { class, mime, data, body, html } = crate::exchange::protected::protected(raw, p)?;
    let file = File::Data { name: crate::exchange::protected::P7M.into(), mime: mime.into(), cid: None, data };
    Some(Protected { class, file, body, html })
}
