// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What a message is beyond a note, as Outlook keeps it: the reverse of what the import reads
//! (`pst/protected.rs`, `pst/report.rs`).
//!
//! Signed and encrypted mail is Exchange's own form of it ([`crate::exchange::protected`]).
//!
//! Reports (RFC 6522): a delivery report is `REPORT.IPM.Note.NDR`, `.DelayedDR` or `.DR` by its
//! recipients' `Action`, a read receipt `REPORT.IPM.Note.IPNRN` or `.IPNNRN` by its
//! `Disposition`. Its status and the message it returns stay among its files (the message as an
//! attached message), and its header block says `multipart/report`, which the import makes it
//! again.

use super::files::File;
use super::*;

/// The longest delivery status or disposition read for a report's class; they are a few lines
/// for each recipient.
const MAX_STATUS: usize = 256 * 1024;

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

/// The class of a report (`raw`, parsed as `p`, `headers` its header block), when it is a
/// delivery report or a read receipt Outlook has one for.
pub(super) fn report(headers: &str, raw: &[u8], p: &mime::Parsed) -> Option<&'static str> {
    let content_type = item::header_value(headers, "Content-Type")?;
    let mut params = content_type.split(';');
    if !params.next()?.trim().eq_ignore_ascii_case("multipart/report") {
        return None;
    }
    let kind = params.filter_map(|x| x.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case("report-type"))?.1;
    let kind = kind.trim().trim_matches('"').to_ascii_lowercase();
    let status_type = match kind.as_str() {
        "delivery-status" => "message/delivery-status",
        "disposition-notification" => "message/disposition-notification",
        _ => return None,
    };
    let status = p.attachments.iter().find(|a| a.mime.eq_ignore_ascii_case(status_type) && a.size <= MAX_STATUS)?;
    let status = mime::attachment_data(raw, status.index)?;
    class_of(&kind, &String::from_utf8_lossy(status.get(..MAX_STATUS.min(status.len()))?))
}

/// A report's class from its `report-type` (lower case) and its status's text, read as the
/// message list reads it (`mime::report_of_status`).
fn class_of(kind: &str, status: &str) -> Option<&'static str> {
    Some(match mime::report_of_status(kind, status)? {
        mime::Report::Failed => "REPORT.IPM.Note.NDR",
        mime::Report::Delayed => "REPORT.IPM.Note.DelayedDR",
        mime::Report::Delivered => "REPORT.IPM.Note.DR",
        mime::Report::Displayed => "REPORT.IPM.Note.IPNRN",
        mime::Report::Deleted => "REPORT.IPM.Note.IPNNRN",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_classes() {
        let dsn = |actions: &[&str]| {
            let mut s = "Reporting-MTA: dns; mx.example\r\n".to_string();
            for a in actions {
                s.push_str(&format!("\r\nFinal-Recipient: rfc822; a@example.com\r\nAction: {a}\r\nStatus: 5.0.0\r\n"));
            }
            class_of("delivery-status", &s)
        };
        assert_eq!(dsn(&["delivered", "failed"]), Some("REPORT.IPM.Note.NDR"));
        assert_eq!(dsn(&["Delayed"]), Some("REPORT.IPM.Note.DelayedDR"));
        assert_eq!(dsn(&["relayed (gatewayed)"]), Some("REPORT.IPM.Note.DR"));
        assert_eq!(dsn(&["unknown"]), None);
        assert_eq!(dsn(&[]), None);
        let mdn = |d: &str| class_of("disposition-notification", &format!("Final-Recipient: rfc822; a@b\nDisposition: {d}\n"));
        assert_eq!(mdn("manual-action/MDN-sent-manually; displayed"), Some("REPORT.IPM.Note.IPNRN"));
        assert_eq!(mdn("automatic-action/MDN-sent-automatically;\n deleted/error"), Some("REPORT.IPM.Note.IPNNRN"));
        assert_eq!(mdn("automatic-action/MDN-sent-automatically; processed"), None);
        assert_eq!(mdn("displayed"), None);
    }
}
