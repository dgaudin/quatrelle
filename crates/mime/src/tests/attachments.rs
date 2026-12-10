// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a message's attachments and what the HTML shows of them.

use super::*;

mod kept_cid;
mod parts_listed;
mod percent;
mod server_html;
mod text_attach;

/// What a file is opened as (upstream #434): a message, its international kind or an .eml, an
/// Outlook message file by its type or its name.
#[test]
fn message_files_are_told_apart() {
    use crate::attachments::{is_outlook_message_file, text_preview_kind};
    assert_eq!(text_preview_kind("message/rfc822", "x.bin"), Some("message"));
    assert_eq!(text_preview_kind("message/global", "x.bin"), Some("message"), "RFC 6532 opens as rfc822 does");
    assert_eq!(text_preview_kind("TEXT/Calendar", "invite.ics"), Some("text"));
    assert_eq!(text_preview_kind("application/octet-stream", "note.EML"), Some("message"));
    assert!(!is_outlook_message_file("message/rfc822", "a.eml"));
    assert!(is_outlook_message_file("application/vnd.ms-outlook", "a.bin"));
    assert!(is_outlook_message_file("application/octet-stream", "Report.MSG"));
    assert!(!is_outlook_message_file("message/global", "a.eml"));
}
