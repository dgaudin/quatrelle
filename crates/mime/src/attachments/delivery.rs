// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which message a delivery report is about, and what it says became of it for each recipient
//! (RFC 3464): the id the sender gave the envelope (`Original-Envelope-Id`, which Quatrelle sets
//! to the message's `Message-ID`), else the `Message-ID` of the message returned with it, else the
//! ones the report's own header says it answers.
//!
//! Anyone can write a report, so this only reads what it claims: whether it names a message that
//! was sent is for the engine to find out. Everything is bounded: the status by
//! [`MAX_KIND_PART`], the recipients by [`MAX_REPORTED`], each address and id by its length.

use quatrelle_model::thread::norm_id;

use super::kind::{MAX_KIND_PART, Report, report_of_status};
use super::*;

/// The most recipients kept from a report; more are only counted.
pub const MAX_REPORTED: usize = 200;
/// The longest address kept, in characters (RFC 5321's 64 + 1 + 255).
pub(super) const ADDRESS_MAX: usize = 320;
/// The longest id kept, in characters.
const ID_MAX: usize = 900;
/// The most ids kept from one report.
pub const MAX_IDS: usize = 3;

/// What became of the message for one recipient.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reported {
    pub address: String,
    pub action: Report,
}

/// What a delivery report claims.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeliveryReport {
    /// The ids it gives the message it's about, without brackets, the envelope's first.
    pub ids: Vec<String>,
    pub recipients: Vec<Reported>,
    /// Recipients past [`MAX_REPORTED`].
    pub more: usize,
}

/// An `xtext` value (RFC 3461 §4) read: `+3C` is `<`. As it was, when it isn't any.
fn from_xtext(v: &str) -> String {
    let mut out = Vec::with_capacity(v.len());
    let mut bytes = v.bytes();
    while let Some(b) = bytes.next() {
        if b != b'+' {
            out.push(b);
            continue;
        }
        let pair: Vec<u8> = bytes.by_ref().take(2).collect();
        let byte = std::str::from_utf8(&pair).ok().filter(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()));
        match byte.and_then(|p| u8::from_str_radix(p, 16).ok()) {
            Some(b) => out.push(b),
            None => return v.to_string(),
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| v.to_string())
}

/// An id worth looking for: not empty, not too long, on one line.
pub(super) fn id(v: &str) -> Option<String> {
    let v = v.trim();
    let fits = v.chars().count() <= ID_MAX && !v.chars().any(|c| c.is_control() || c.is_whitespace());
    fits.then(|| norm_id(v)).filter(|v| !v.is_empty())
}

/// The fields of one block of a status, their folded lines joined.
pub(super) fn fields(block: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in block.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some((_, v)) = out.last_mut() {
                v.push(' ');
                v.push_str(line.trim());
            }
        } else if let Some((n, v)) = line.split_once(':') {
            out.push((n.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    out
}

/// The id a report's own header says it answers (`In-Reply-To`, else the last of its
/// `References`), after those in `ids`: Exchange names the message there.
pub(super) fn named_ids(m: &Message<'_>, ids: &mut Vec<String>) {
    let mut answered = crate::ids(m.in_reply_to()).into_iter().chain(crate::ids(m.references()).into_iter().rev());
    if let Some(given) = answered.find_map(|v| id(&v)).filter(|given| !ids.contains(given)) {
        ids.push(given);
    }
}

/// What a message that is a delivery report says; `None` for any other, or one that names no
/// recipient's fate.
pub fn delivery_report(raw: &[u8]) -> Option<DeliveryReport> {
    // Most mail isn't one, and its header says so: nothing else of it is read.
    if !super::kind::is_delivery_report(&MessageParser::default().parse_headers(raw)?) {
        return None;
    }
    let m = MessageParser::default().parse(raw)?;
    if !super::kind::is_delivery_report(&m) {
        return None;
    }
    let status = m.root().parts().find(|p| part_mime(*p) == "message/delivery-status").map(contents)?;
    if status.len() > MAX_KIND_PART {
        return None;
    }
    let status = String::from_utf8_lossy(&status).replace("\r\n", "\n");
    let mut out = DeliveryReport::default();
    for block in status.split("\n\n") {
        let fields = fields(block);
        let field = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        if out.ids.is_empty()
            && let Some(envelope) = field("original-envelope-id").and_then(|v| id(&from_xtext(v)))
        {
            out.ids.push(envelope);
        }
        // Who it was sent to, as the sender wrote it, before who it ended up at.
        let Some(who) = field("original-recipient").or_else(|| field("final-recipient")) else { continue };
        let Some(action) = field("action").and_then(|a| report_of_status("delivery-status", &format!("Action: {a}"))) else { continue };
        let address = from_xtext(who.split_once(';').map_or(who, |(_, a)| a).trim());
        let address = address.trim().trim_start_matches('<').trim_end_matches('>');
        if address.is_empty() || address.chars().count() > ADDRESS_MAX || address.chars().any(char::is_control) {
            continue;
        }
        if out.recipients.len() < MAX_REPORTED {
            out.recipients.push(Reported { address: address.to_string(), action });
        } else {
            out.more = out.more.saturating_add(1);
        }
    }
    // The message returned with it, whole or its header alone: only its start is read.
    let returned = m
        .root()
        .parts()
        .find(|p| matches!(part_mime(*p).as_str(), "message/rfc822" | "text/rfc822-headers" | "message/global-headers" | "message/global"));
    if let Some(p) = returned {
        let start = head(&p);
        let given = MessageParser::default().parse(start.as_bytes()).and_then(|r| r.message_id().and_then(id));
        if let Some(given) = given.filter(|g| !out.ids.contains(g)) {
            out.ids.push(given);
        }
    }
    // What it names is what it's about; its header may refer to the whole conversation. (An
    // envelope's id that isn't a Message-ID is another's own numbering: it names none.)
    if !out.ids.iter().any(|i| i.contains('@')) {
        named_ids(&m, &mut out.ids);
    }
    (!out.recipients.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(status: &str, returned: &str) -> Vec<u8> {
        format!(
            "From: postmaster@mx.example\r\nTo: me@studio.example\r\nContent-Type: multipart/report; report-type=delivery-status; boundary=b\r\n\r\n\
             --b\r\nContent-Type: text/plain\r\n\r\nIt went.\r\n\
             --b\r\nContent-Type: message/delivery-status\r\n\r\n{status}\r\n{returned}--b--\r\n"
        )
        .into_bytes()
    }

    const HEADERS: &str = "--b\r\nContent-Type: text/rfc822-headers\r\n\r\nMessage-ID: <m1@studio.example>\r\nSubject: Plans\r\n\r\n";
    const WHOLE: &str = "--b\r\nContent-Type: message/rfc822\r\n\r\nMessage-ID: <m1@studio.example>\r\nSubject: Plans\r\n\r\nHello\r\n";

    #[test]
    fn a_report_names_its_message_and_what_became_of_it() {
        let status = "Reporting-MTA: dns; mx.example\r\nOriginal-Envelope-Id: m1+40studio.example\r\n\r\n\
                      Final-Recipient: rfc822; box7@inside.example\r\nOriginal-Recipient: rfc822;ana+2Bnews@contoso.example\r\nAction: delivered\r\nStatus: 2.0.0\r\n\r\n\
                      Final-Recipient: rfc822; zoe@contoso.example\r\nAction: failed (no such\r\n mailbox)\r\nStatus: 5.1.1\r\n";
        for returned in [HEADERS, WHOLE, ""] {
            let r = delivery_report(&report(status, returned)).unwrap();
            assert_eq!(r.ids, ["m1@studio.example"], "{returned}");
            let said: Vec<(&str, Report)> = r.recipients.iter().map(|x| (x.address.as_str(), x.action)).collect();
            assert_eq!(said, [("ana+news@contoso.example", Report::Delivered), ("zoe@contoso.example", Report::Failed)]);
        }
        // Without the envelope's id, the message returned names it.
        let bare = "Reporting-MTA: dns; mx.example\r\n\r\nFinal-Recipient: rfc822; zoe@contoso.example\r\nAction: delayed\r\n";
        for returned in [HEADERS, WHOLE] {
            assert_eq!(delivery_report(&report(bare, returned)).unwrap().ids, ["m1@studio.example"]);
        }
        assert!(delivery_report(&report(bare, "")).unwrap().ids.is_empty());
        // Nor returned: the report's own header says which it answers.
        let answers = [b"In-Reply-To: <m1@studio.example>\r\n".as_slice(), &report(bare, "")].concat();
        assert_eq!(delivery_report(&answers).unwrap().ids, ["m1@studio.example"]);
        // It says which it's about: its header, which may refer to a whole conversation, adds nothing.
        let another = [b"In-Reply-To: <m0@studio.example>\r\n".as_slice(), &report(bare, HEADERS)].concat();
        assert_eq!(delivery_report(&another).unwrap().ids, ["m1@studio.example"]);
        // Another system's own number for the envelope names no message.
        let numbered = format!("Original-Envelope-Id: 4711\r\n{bare}");
        let numbered = [b"In-Reply-To: <m1@studio.example>\r\n".as_slice(), &report(&numbered, "")].concat();
        assert!(delivery_report(&numbered).unwrap().ids.contains(&"m1@studio.example".to_string()));
    }

    #[test]
    fn a_hostile_report_is_bounded() {
        let mut status = "Reporting-MTA: dns; mx.example\r\n".to_string();
        for n in 0..500 {
            status.push_str(&format!("\r\nFinal-Recipient: rfc822; p{n}@x.example\r\nAction: failed\r\n"));
        }
        let r = delivery_report(&report(&status, "")).unwrap();
        assert_eq!((r.recipients.len(), r.more), (MAX_REPORTED, 500 - MAX_REPORTED));
        let one = |fields: &str| delivery_report(&report(&format!("{fields}\r\n\r\nFinal-Recipient: rfc822; a@x.example\r\nAction: failed\r\n"), ""));
        for odd in
            [format!("Original-Envelope-Id: {}", "x".repeat(ID_MAX + 1)), "Original-Envelope-Id: a+0D+0Ab".into(), "Original-Envelope-Id: +20".into()]
        {
            assert!(one(&odd).unwrap().ids.is_empty(), "{}", &odd[..30.min(odd.len())]);
        }
        assert_eq!(one("Original-Envelope-Id: a+zzb@x").unwrap().ids, ["a+zzb@x"], "not xtext: as it was written");
        // An address of a thousand characters, one with a line break in it: left out.
        let long = format!("\r\nFinal-Recipient: rfc822; {}@x.example\r\nAction: failed\r\n", "a".repeat(1000));
        assert_eq!(delivery_report(&report(&long, "")), None);
        assert_eq!(delivery_report(&report("\r\nFinal-Recipient: rfc822; a+0Ab@x.example\r\nAction: failed\r\n", "")), None);
        // A status too long to be one, a report that is a receipt, and mail that isn't a report.
        assert_eq!(delivery_report(&report(&format!("X: {}\r\n{status}", "x".repeat(MAX_KIND_PART)), "")), None);
        assert_eq!(
            delivery_report(
                b"From: a@x.example\r\nContent-Type: message/delivery-status\r\n\r\n\r\nFinal-Recipient: rfc822; a@x\r\nAction: failed\r\n"
            ),
            None
        );
    }

    proptest::proptest! {
        #[test]
        fn any_status_reads(status in "[A-Za-z:;+ \r\n@.-]{0,600}", tail in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)) {
            let _ = delivery_report(&report(&status, HEADERS));
            let _ = delivery_report(&tail);
        }
    }
}
