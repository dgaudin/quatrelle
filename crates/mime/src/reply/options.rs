// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message being written asks of its sending, kept in its draft's copy, and what it says
//! of itself in the headers everyone reads (`Sensitivity`, `Expires`: RFC 2156).
//!
//! The delivery receipt, the sent copy's folder, the time to send at and the voting buttons have
//! no header of their own (or none a recipient should read): a draft's copy, never mail sent,
//! keeps them in one [`OPTIONS_HEADER`]. A draft comes from the mail server, so the header is
//! hostile: bounded, and anything in it that isn't an option's value is left out.

use std::collections::BTreeMap;

use quatrelle_model::merge::{self, Names};
use quatrelle_model::{SendOptions, expiry};

use super::links::folded_field;
use super::*;

/// The header a draft's copy keeps its options in: the standard base64 of [`DraftOptions`]' JSON,
/// folded. Never in mail sent.
pub const OPTIONS_HEADER: &str = "X-Quatrelle-Options";

/// The longest value of the header as written, folding and all.
const FIELD_MAX: usize = 16 << 10;
/// The longest voting buttons kept, in characters.
const VOTING_MAX: usize = 1_000;

/// What a draft's copy keeps of its sending.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DraftOptions {
    #[serde(deserialize_with = "SendOptions::lenient")]
    pub send: SendOptions,
    /// When it's to go (Unix seconds; 0: at once).
    pub send_after: i64,
    /// Its voting buttons, `;`-separated.
    pub voting: String,
    /// It's a mail merge: its people, kept in the copy's Bcc, are each written to on their own.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "DraftMerge::lenient")]
    pub merge: Option<DraftMerge>,
}

/// What a draft's copy keeps of its mail merge: not the list itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DraftMerge {
    /// What the message calls a contact's fields.
    pub names: Names,
    /// What's written in place of the empty ones.
    pub instead: BTreeMap<String, String>,
    /// The file its list was, by its name.
    pub file: Option<String>,
}

/// The most fields a draft says what's written in place of.
const INSTEAD_FIELDS: usize = 100;

impl DraftMerge {
    /// None for one that can't be read: the draft's other options stay.
    fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<DraftMerge>, D::Error> {
        Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
    }

    /// As it can be used: the header comes from the mail server.
    fn sound(mut self) -> DraftMerge {
        self.names = self.names.into_iter().map(|(d, n)| (d, merge::field_name(&n))).filter(|(_, n)| !n.is_empty()).collect();
        let instead = self.instead.into_iter().take(INSTEAD_FIELDS).map(|(n, t)| (merge::field_name(&n), merge::value(&t).0));
        self.instead = instead.filter(|(n, t)| !n.is_empty() && !t.is_empty()).collect();
        self.file = self.file.map(|f| merge::field_name(&f)).filter(|f| !f.is_empty());
        self
    }
}

/// `raw` (a draft's copy) with its options in an [`OPTIONS_HEADER`], before its blank line; as it
/// was when it has none to keep.
pub fn with_draft_options(raw: Vec<u8>, options: &DraftOptions) -> Vec<u8> {
    if *options == DraftOptions::default() {
        return raw;
    }
    let (Some(end), Ok(json)) = (header_end(&raw).map(|r| r.start), serde_json::to_string(options)) else { return raw };
    let mut head = String::new();
    folded_field(&mut head, OPTIONS_HEADER, &encodify::base64::STANDARD.encode(json));
    let mut out = Vec::with_capacity(raw.len().saturating_add(head.len()));
    out.extend_from_slice(raw.get(..end).unwrap_or_default());
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(raw.get(end..).unwrap_or_default());
    out
}

/// The options a draft's copy keeps ([`with_draft_options`]): none for a header too long, or that
/// isn't one Quatrelle wrote. Only the header is read.
pub fn draft_options(raw: &[u8]) -> DraftOptions {
    let head = header_end(raw).and_then(|r| raw.get(..r.end)).unwrap_or(raw);
    let read = || {
        let m = MessageParser::default().parse(head)?;
        let value = m.root().headers().all(OPTIONS_HEADER).next()?.raw_value().to_vec();
        if value.len() > FIELD_MAX {
            return None;
        }
        let b64: Vec<u8> = value.into_iter().filter(|b| !b.is_ascii_whitespace()).collect();
        serde_json::from_slice::<DraftOptions>(&encodify::base64::STANDARD.decode(&b64).ok()?).ok()
    };
    let mut o = read().unwrap_or_default();
    o.send_after = expiry(o.send_after);
    if o.voting.chars().count() > VOTING_MAX || o.voting.chars().any(char::is_control) {
        o.voting.clear();
    }
    o.merge = o.merge.map(DraftMerge::sound);
    o
}

/// The sensitivity and expiry (0: none) a saved message says in its own headers.
pub fn written_properties(raw: &[u8]) -> (Sensitivity, i64) {
    let head = header_end(raw).and_then(|r| raw.get(..r.end)).unwrap_or(raw);
    MessageParser::default().parse(head).map_or((Sensitivity::Normal, 0), |m| (sensitivity_of(&m), expires_of(&m)))
}

pub(crate) fn sensitivity_of(m: &Message<'_>) -> Sensitivity {
    header_raw(m.root(), "Sensitivity").map(Sensitivity::from_header).unwrap_or_default()
}

/// The longest date read, in bytes (`Thu, 24 Dec 2026 18:00:00 +0100 (CET)` is 38).
const DATE_MAX: usize = 100;

/// When a message expires: its `Expires`, else the older `Expiry-Date` RFC 2156 replaced (the
/// order Exchange reads them in). One that isn't a mail date is none: news and web programs write
/// `Expires: 0` or `-1`.
pub(crate) fn expires_of(m: &Message<'_>) -> i64 {
    let date = |name: &str| {
        let v = header_raw(m.root(), name)?.trim();
        let d = mail_parser::DateTime::parse_rfc822(v.get(..v.len().min(DATE_MAX))?)?;
        Some(expiry(d.to_timestamp())).filter(|t| *t != 0)
    };
    date("Expires").or_else(|| date("Expiry-Date")).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quatrelle_model::SentCopy;

    const WHEN: i64 = 1_798_131_600;

    fn written(d: Draft) -> Vec<u8> {
        build(&d, &EmailAddress::new("Me", "me@studio.example"), 1_700_000_000, "m@studio.example").unwrap()
    }

    fn head(raw: &[u8]) -> String {
        String::from_utf8_lossy(&raw[..header_end(raw).unwrap().start]).into_owned()
    }

    #[test]
    fn sensitivity_and_expiry_are_said_in_the_message_and_read_back() {
        for s in Sensitivity::ALL {
            let raw = written(Draft { sensitivity: s, expires: WHEN, body: "Hi".into(), ..Default::default() });
            let m = summary_from_header(&raw, MessageKey::default(), Flags::default(), 0, 0);
            assert_eq!((m.sensitivity, m.expires), (s, WHEN), "{}", head(&raw));
            assert_eq!(written_properties(&raw), (s, WHEN));
            let p = parse(&raw).unwrap();
            assert_eq!((p.sensitivity, p.expires), (s, WHEN));
        }
        let plain = head(&written(Draft { body: "Hi".into(), ..Default::default() }));
        assert!(!plain.contains("Sensitivity") && !plain.contains("Expires"), "{plain}");
        let said = head(&written(Draft { sensitivity: Sensitivity::Confidential, expires: WHEN, ..Default::default() }));
        assert!(said.contains("Sensitivity: Company-Confidential\r\n"), "{said}");
    }

    #[test]
    fn a_received_date_that_isnt_one_expires_nothing() {
        let read =
            |h: &str| summary_from_header(format!("From: a@b.example\r\n{h}\r\n\r\n").as_bytes(), MessageKey::default(), Flags::default(), 0, 0);
        for h in [
            "Expires: 0",
            "Expires: -1",
            "Expires: now",
            "Expires:",
            "Expires: Thu, 01 Jan 1970 00:00:00 GMT",
            "Expires: Mon, 01 Jan 1601 00:00:00 +0000",
            "Expires: Fri, 99 Dec 99999 99:99:99 +9999",
            "Expires: \u{e9}\u{e9}\u{e9}",
            "Sensitivity: Secret\r\n",
        ] {
            let m = read(h);
            assert_eq!((m.expires, m.sensitivity), (0, Sensitivity::Normal), "{h}");
        }
        let _ = read(&format!("Expires: {}é", "x".repeat(DATE_MAX - 1)));
        assert_eq!(read("Expiry-Date: Thu, 24 Dec 2026 17:00:00 +0000").expires, WHEN);
        assert_eq!(read("Expiry-Date: Thu, 24 Dec 2026 18:00:00 +0000\r\nExpires: Thu, 24 Dec 2026 17:00:00 +0000").expires, WHEN, "Expires first");
    }

    #[test]
    fn a_drafts_options_come_back() {
        let raw = written(Draft { subject: "Plans".into(), body: "Hi".into(), ..Default::default() });
        assert_eq!(with_draft_options(raw.clone(), &DraftOptions::default()), raw, "nothing written for a message like any other");
        let o = DraftOptions {
            send: SendOptions { delivery_receipt: true, copy: SentCopy::Folder("Projets/Été\u{1F33B}".into()) },
            send_after: WHEN,
            voting: "Yes;No".into(),
            merge: Some(DraftMerge {
                names: merge::names(),
                instead: BTreeMap::from([("Prénom".into(), "à tous".into())]),
                file: Some("list.csv".into()),
            }),
        };
        let kept = with_draft_options(raw, &o);
        assert_eq!(draft_options(&kept), o);
        assert!(head(&kept).lines().all(|l| l.len() <= 78), "{}", head(&kept));
        let p = parse(&kept).unwrap();
        assert_eq!((p.subject.as_str(), p.text.trim()), ("Plans", "Hi"));
    }

    #[test]
    fn a_hostile_options_header_asks_for_nothing() {
        let with = |v: &str| draft_options(format!("Subject: x\r\n{OPTIONS_HEADER}: {v}\r\n\r\nbody").as_bytes());
        let b64 = |json: &str| encodify::base64::STANDARD.encode(json);
        // Its time is good: only its length holds it back.
        let long = b64(&format!(r#"{{"sendAfter":1800000000,"voting":"{}"}}"#, "y".repeat(FIELD_MAX)));
        for v in ["", "not base64!", &b64("[]"), &b64("{\"sendAfter\":\"soon\"}"), &b64(r#"{"sendAfter":-5,"voting":"a\u0000b"}"#), &long] {
            assert_eq!(with(v), DraftOptions::default(), "{}", v.chars().take(60).collect::<String>());
        }
        // One bad value takes nothing else with it.
        let o = with(&b64(r#"{"send":{"copy":{"folder":"a\nb"},"deliveryReceipt":true},"voting":"Yes"}"#));
        assert_eq!((o.send.copy, o.send.delivery_receipt, o.voting.as_str()), (SentCopy::Usual, true, "Yes"));
        let o = with(&b64(r#"{"merge":{"names":{"nothing":"x"}},"voting":"Yes"}"#));
        assert_eq!((o.merge, o.voting.as_str()), (None, "Yes"));
        // What it says of a mail merge is used as a list's own names and values are.
        let m = with(&b64(r#"{"merge":{"names":{"firstName":"«Pré\nnom»"},"instead":{"a":"x\u0000y\ue005","»":"z"},"file":"l\r\nBcc: x"}}"#))
            .merge
            .unwrap();
        assert_eq!(m.names.values().collect::<Vec<_>>(), ["Pré nom"]);
        assert_eq!((m.instead, m.file.as_deref()), (BTreeMap::from([("a".into(), "xy".into())]), Some("l Bcc: x")));
        // In the body, it's text.
        assert_eq!(
            draft_options(format!("Subject: x\r\n\r\n{OPTIONS_HEADER}: {}\r\n", b64(r#"{"voting":"Yes"}"#)).as_bytes()),
            DraftOptions::default()
        );
    }

    proptest::proptest! {
        #[test]
        fn any_header_reads(raw in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..2048)) {
            let _ = (draft_options(&raw), written_properties(&raw));
        }
    }
}
