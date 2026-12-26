// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a sent message asked to be told of (its delivery, its reading), as its own copy says; and
//! which message a read receipt is about (RFC 8098), and what it says became of it.
//!
//! A receipt is written by whoever it is from: it speaks for that address alone, whatever others
//! it names, and only for a recipient, which is for the engine to check. Its notification is
//! bounded by [`MAX_KIND_PART`], each id by its length.

use quatrelle_model::EmailAddress;

use super::delivery::{fields, id, named_ids};
use super::kind::{MAX_KIND_PART, report_of_status, report_type};
use super::*;

/// In the copy kept of a message whose delivery is to be reported: SMTP says it on the envelope
/// alone (RFC 3461). It isn't in what goes out, nor given on with the copy ([`crate::given_on`]).
const RECEIPT_HEADER: &str = "X-Quatrelle-Delivery-Receipt";

/// What a sent message's copy says of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SentSays {
    pub message_id: String,
    /// To, Cc, and Bcc where the copy has it.
    pub recipients: Vec<EmailAddress>,
    pub names_bcc: bool,
    /// A receipt was asked for when it's read (`Disposition-Notification-To`).
    pub read_receipt: bool,
    /// Its delivery was to be reported: noted by Quatrelle, or `Return-Receipt-To`, which Exchange
    /// writes for it ([MS-OXCMAIL] 2.1.3.1.5).
    pub delivery_receipt: bool,
}

/// The copy `raw` of a message sent, noting that its delivery was to be reported.
pub fn note_delivery_receipt(raw: &[u8]) -> Vec<u8> {
    [format!("{RECEIPT_HEADER}: asked\r\n").as_bytes(), raw].concat()
}

/// What the header of a sent message's copy says.
pub fn sent_says(raw: &[u8]) -> Option<SentSays> {
    let m = MessageParser::default().parse_headers(raw)?;
    let has = |name: &str| header_raw(m.root(), name).is_some_and(|v| !v.trim().is_empty());
    let bcc = crate::addrs(m.bcc());
    Some(SentSays {
        message_id: m.message_id().map(norm_id).unwrap_or_default(),
        names_bcc: !bcc.is_empty(),
        recipients: crate::addrs(m.to()).into_iter().chain(crate::addrs(m.cc())).chain(bcc).collect(),
        read_receipt: has("Disposition-Notification-To"),
        delivery_receipt: has(RECEIPT_HEADER) || has("Return-Receipt-To"),
    })
}

/// Whether the receiving server wrote that a message failed its sender's domain's check
/// (`dmarc=fail`), from its source: who it says it's from isn't confirmed.
pub fn sender_unconfirmed(raw: &[u8]) -> bool {
    dmarc_failed(raw)
}

/// What a message that is a read receipt says: the ids of the message it's about, and, for the
/// one address it is from, that it was read or deleted. `None` for any other message.
pub fn read_receipt(raw: &[u8]) -> Option<DeliveryReport> {
    let is_one = |m: &Message<'_>| report_type(m).is_some_and(|t| t == "disposition-notification");
    // Most mail isn't one, and its header says so: nothing else of it is read.
    if !is_one(&MessageParser::default().parse_headers(raw)?) {
        return None;
    }
    let m = MessageParser::default().parse(raw).filter(is_one)?;
    let said = m.root().parts().find(|p| part_mime(*p) == "message/disposition-notification").map(contents)?;
    if said.len() > MAX_KIND_PART {
        return None;
    }
    let said = String::from_utf8_lossy(&said).replace("\r\n", "\n");
    let action = report_of_status("disposition-notification", &said)?;
    let address = crate::addrs(m.from()).into_iter().next().map(|a| a.email).filter(|a| !a.chars().any(char::is_control))?;
    if address.chars().count() > super::delivery::ADDRESS_MAX {
        return None;
    }
    let original = fields(&said).into_iter().find(|(n, _)| n == "original-message-id").and_then(|(_, v)| id(&v));
    let mut ids: Vec<String> = original.into_iter().collect();
    if ids.is_empty() {
        named_ids(&m, &mut ids);
    }
    Some(DeliveryReport { ids, recipients: vec![Reported { address, action }], more: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt(head: &str, said: &str) -> Vec<u8> {
        format!(
            "From: Ana <ana@contoso.example>\r\nTo: me@studio.example\r\n{head}Content-Type: multipart/report; report-type=disposition-notification; boundary=b\r\n\r\n\
             --b\r\nContent-Type: text/plain\r\n\r\nRead.\r\n--b\r\nContent-Type: message/disposition-notification\r\n\r\n{said}\r\n--b--\r\n"
        )
        .into_bytes()
    }

    const SHOWN: &str = "Disposition: automatic-action/MDN-sent-automatically; displayed\r\n";

    /// It speaks for the address it's from alone, whoever else it names.
    #[test]
    fn a_read_receipt_names_its_message_and_speaks_for_its_sender() {
        let said = format!("Final-Recipient: rfc822; boss@contoso.example\r\nOriginal-Message-ID: <m1@studio.example>\r\n{SHOWN}");
        let r = read_receipt(&receipt("In-Reply-To: <m0@studio.example>\r\n", &said)).unwrap();
        assert_eq!(r.ids, ["m1@studio.example"], "what it names is what it's about, whatever its header refers to");
        assert_eq!(r.recipients, [Reported { address: "ana@contoso.example".into(), action: Report::Displayed }]);
        let gone =
            read_receipt(&receipt("", "Original-Message-ID:\r\n <m1@studio.example>\r\nDisposition: manual-action/MDN-sent-manually; deleted\r\n"))
                .unwrap();
        assert_eq!((gone.ids.as_slice(), gone.recipients[0].action), (["m1@studio.example".to_string()].as_slice(), Report::Deleted));
        assert_eq!(delivery_report(&receipt("", SHOWN)), None, "not a delivery report");
        assert_eq!(read_receipt(b"From: a@x.example\r\nContent-Type: message/disposition-notification\r\n\r\nDisposition: a; displayed\r\n"), None);
    }

    #[test]
    fn a_hostile_receipt_is_bounded() {
        for bad in ["a b@x", &"x".repeat(901), ""] {
            let r = read_receipt(&receipt("", &format!("Original-Message-ID: {bad}\r\n{SHOWN}"))).unwrap();
            assert!(r.ids.is_empty(), "{bad:.20}");
        }
        let many: String = (0..5_000).map(|n| format!(" <r{n}@x.example>\r\n")).collect();
        let r = read_receipt(&receipt(&format!("References:{many}"), SHOWN)).unwrap();
        assert_eq!(r.ids, ["r4999@x.example"], "the last is the message answered");
        assert_eq!(read_receipt(&receipt("", &format!("X: {}\r\n{SHOWN}", "x".repeat(MAX_KIND_PART)))), None);
        assert_eq!(read_receipt(&receipt("", "Disposition: a; dispatched\r\n")), None);
    }

    #[test]
    fn a_copy_says_what_was_asked() {
        let raw = b"From: me@studio.example\r\nTo: Ana <ana@contoso.example>\r\nMessage-ID: <m1@studio.example>\r\n\r\nReturn-Receipt-To: x@y\r\n";
        let plain = sent_says(raw).unwrap();
        assert_eq!((plain.message_id.as_str(), plain.read_receipt, plain.delivery_receipt), ("m1@studio.example", false, false));
        let noted = note_delivery_receipt(raw);
        let says =
            sent_says(&[b"Bcc: kai@contoso.example\r\nDisposition-Notification-To: me@studio.example\r\n", noted.as_slice()].concat()).unwrap();
        assert!(says.read_receipt && says.delivery_receipt && says.names_bcc && says.recipients.len() == 2);
        assert_eq!(crate::given_on(noted), raw, "its writer's alone");
        assert!(sent_says(b"Return-Receipt-To: me@studio.example\r\n\r\n").unwrap().delivery_receipt);
    }

    proptest::proptest! {
        #[test]
        fn any_receipt_reads(said in "[A-Za-z:;<>+ \r\n@./-]{0,400}", raw in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)) {
            let _ = read_receipt(&receipt("", &said));
            let _ = (read_receipt(&raw), sent_says(&raw));
        }
    }
}
