// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Signed and encrypted mail as Exchange and Outlook keep it (MS-OXOSMIME 2.1): a clear-signed
//! message is `IPM.Note.SMIME.MultipartSigned` with one attachment, `smime.p7m`
//! (`multipart/signed`), holding the whole signed entity, its `Content-*` header fields and all;
//! an opaque-signed or encrypted one is `IPM.Note.SMIME` with `smime.p7m`
//! (`application/pkcs7-mime`) holding the CMS. The body is the text Quatrelle shows: what was
//! signed (for an opaque signature, the content it carries), nothing for encrypted mail.
//! Written so in a data file, and in a Microsoft 365 mailbox.

use quatrelle_mime as mime;
use quatrelle_mime::pgp;
use quatrelle_mime::smime::{self, Protection};

const SIGNED: &str = "IPM.Note.SMIME.MultipartSigned";
const OPAQUE: &str = "IPM.Note.SMIME";

/// The name of the one attachment.
pub(crate) const P7M: &str = "smime.p7m";

/// A signed or encrypted message as Exchange keeps it.
pub(crate) struct Protected {
    pub(crate) class: &'static str,
    /// What its [`P7M`] is, and holds.
    pub(crate) mime: &'static str,
    pub(crate) data: Vec<u8>,
    pub(crate) body: String,
    pub(crate) html: Option<String>,
}

/// `raw` (parsed as `p`) as Exchange keeps it when it is signed or encrypted as a whole, with
/// S/MIME.
pub(crate) fn protected(raw: &[u8], p: &mime::Parsed) -> Option<Protected> {
    if !smime::is_protected(raw) {
        return None;
    }
    let cms = |data, body, html| Protected { class: OPAQUE, mime: "application/pkcs7-mime", data, body, html };
    match smime::protection(raw) {
        Protection::None => None,
        Protection::Signed { .. } => Some(clear_signed(raw, p)),
        Protection::Opaque(data) => {
            // What the signature carries, as the reading pane shows it.
            let shown = quatrelle_smime::carried(&data).ok().map(|content| smime::with_entity(raw, &content));
            let body = shown.as_deref().and_then(mime::parse).map(|s| s.text).unwrap_or_default();
            let html = shown.as_deref().and_then(mime::html_body);
            Some(cms(data, body, html))
        }
        Protection::Encrypted(data) => Some(cms(data, String::new(), None)),
    }
}

/// A message signed with OpenPGP (`multipart/signed`): kept as any clear-signed one, which the
/// specification doesn't tie to a protocol.
pub(crate) fn pgp_signed(raw: &[u8], p: &mime::Parsed) -> Option<Protected> {
    matches!(pgp::protection(raw), pgp::Protection::Signed { .. }).then(|| clear_signed(raw, p))
}

fn clear_signed(raw: &[u8], p: &mime::Parsed) -> Protected {
    Protected { class: SIGNED, mime: "multipart/signed", data: smime::entity_of(raw).1, body: p.text.clone(), html: mime::html_body(raw) }
}
