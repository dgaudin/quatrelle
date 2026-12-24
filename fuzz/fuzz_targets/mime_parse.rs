// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message source as it comes from a server or a file: parsed for reading, for the message
//! list and for search, and its attachments taken out; told signed or encrypted from its header
//! alone, never wrongly told it isn't; its protected header fields and the sender named inside
//! taken from an entity; told a report, meeting mail or automatic reply from its
//! source; given a new subject, and told the copy of another or not (issue #392); attached to
//! another, without who had it in blind copy; and as an export to a data file takes it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime as mime;
use quatrelle_model::{Flags, MessageKey};

fuzz_target!(|raw: &[u8]| {
    let key = MessageKey { account: "a".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let size = u32::try_from(raw.len()).unwrap_or(u32::MAX);
    let _ = mime::summary_from_header(raw, key.clone(), Flags::default(), size, 0);
    let _ = mime::summary_from_full(raw, key, Flags::default(), size, 0);
    let _ = mime::search_text(raw);
    let _ = mime::html_body(raw);
    let _ = mime::message_kind(raw);
    // One its header says isn't protected is not, whatever its body.
    if !mime::smime::is_protected(raw) {
        assert_eq!(mime::smime::protection(raw), mime::smime::Protection::None);
    }
    // Protected header fields taken from an entity inside a message (RFC 9788), and the sender
    // that entity names inside: the input split in two, a message and its entity.
    let (outer, entity) = raw.split_at(raw.len() / 2);
    let _ = mime::smime::with_entity_protected(outer, entity);
    let _ = mime::smime::sender_inside(entity);
    if let Some(p) = mime::parse(raw) {
        for i in 0..p.attachments.len().min(8) {
            let _ = mime::attachment_data(raw, i);
        }
        // Several from one parse, as the reading pane takes a message's pictures.
        let _ = mime::attachments_data(raw, &[0, 1, 5, usize::MAX], 1 << 20, 4 << 20);
        // All of them to be sent again: each as it is alone.
        for (i, a) in mime::attachments_out(raw, &[0, 1]).iter().enumerate() {
            assert_eq!(Some(a), mime::attachment_out(raw, i).as_ref());
        }
        let _ = mime::with_date(raw, 0);
    }
    // A subject changed (issue #392): the source given one, and a source read back from a server
    // told the copy put or not, whichever way round, the input split in two too.
    let changed = mime::with_subject(raw, "Paid \r\n[x]\u{2028}");
    let _ = mime::same_but_subject(raw, &changed);
    let _ = mime::same_source(raw, &changed);
    let _ = mime::written_message_id(raw);
    let _ = mime::is_copy_of(&changed, raw, "Paid");
    let _ = mime::is_copy_of(raw, &changed, "Paid");
    let _ = mime::is_copy_of(outer, entity, "Paid");
    // Attached to another message, nobody in blind copy is read in it.
    let given = mime::given_on(raw.to_vec());
    assert!(mime::parse(&given).is_none_or(|p| p.bcc.is_empty()), "blind copies given on");
    // As an export to a data file reads it: S/MIME, a report's status, attached messages.
    let _ = quatrelle_net::pst_export::message_class(raw);
});
