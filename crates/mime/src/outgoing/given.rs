// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message given on in a file of another ([`given_on`]): forwarded as an attachment, attached to one being
//! written, or among the files of one forwarded. Its own header may say what was its writer's alone: who had it
//! in blind copy (the copy of a message sent has it, and so has a draft), and what Quatrelle notes in a message
//! kept (`X-Quatrelle-…`). None of that goes to whoever the file is for.
//!
//! What is hostile here: the source, a stranger's as often as not, whose lines may end in any way and whose fields
//! may be written so that two readers don't find the same. Lines are told as they will be once sent, a lone
//! carriage return ending one ([`crate::smime::crlf`]); and what is left is read again the way a message is: a field
//! still found there, the header isn't given at all. Only the header is touched: not the body, nor what a signature
//! covers, nor the messages inside it.
//!
//! A message saved in a file is its writer's own copy, and keeps who was in blind copy, as Outlook's does: only what
//! Quatrelle notes for itself stays out of it ([`without_own_fields`]).

use std::borrow::Cow;

use mail_parser::MessageParser;

use super::*;

/// What the name of each of Quatrelle's own fields begins with.
const OWN: &str = "x-quatrelle-";

/// Whether a field of this name is the writer's alone. What a reader may pass over in a name (white space, what
/// can't be printed) doesn't hide it.
fn is_private(name: &[u8]) -> bool {
    matches!(plain(name).as_str(), "bcc" | "resent-bcc") || is_own(name)
}

/// Whether a field of this name is Quatrelle's own.
fn is_own(name: &[u8]) -> bool {
    plain(name).starts_with(OWN)
}

fn plain(name: &[u8]) -> String {
    name.iter().filter(|b| b.is_ascii_graphic()).map(|b| char::from(b.to_ascii_lowercase())).take(64).collect()
}

/// Where the header of `raw` ends: at its first blank line, those before it apart.
fn head_len(raw: &[u8]) -> usize {
    let skipped = raw.iter().take_while(|b| matches!(b, b'\r' | b'\n')).count();
    let rest = raw.get(skipped..).unwrap_or_default();
    skipped.saturating_add(header_end(rest).map_or(rest.len(), |blank| blank.start))
}

/// The source `raw` of a message without what its header says that is its writer's alone (see the module's
/// notes), every line of those fields with them; the rest byte for byte.
pub fn given_on(mut raw: Vec<u8>) -> Vec<u8> {
    let mut len = head_len(&raw);
    // A lone carriage return ends a line of the message sent, whose fields are those then.
    let lone = |head: &[u8]| head.iter().enumerate().any(|(i, b)| *b == b'\r' && head.get(i.saturating_add(1)) != Some(&b'\n'));
    if raw.get(..len).is_some_and(lone) {
        raw = crate::smime::crlf(&raw);
        len = head_len(&raw);
    }
    let kept = without_fields(raw.get(..len).unwrap_or_default(), is_private);
    if kept.len() != len {
        raw.splice(..len, kept.iter().copied());
    }
    if says_private(&kept) {
        raw.splice(..kept.len(), []);
    }
    raw
}

/// The source `raw` of a message saved in a file, without the fields of its header that are Quatrelle's own; the rest
/// byte for byte. A field its sender's server signed (DKIM) stays: it isn't this Quatrelle's.
pub fn without_own_fields(raw: &[u8]) -> Cow<'_, [u8]> {
    let (head, rest) = raw.split_at(head_len(raw).min(raw.len()));
    let kept = without_fields(head, is_own);
    let signed = || {
        let signature = |name: &str| ["dkim-signature", "arc-message-signature"].iter().any(|s| name.eq_ignore_ascii_case(s));
        let names_ours = |value: &[u8]| value.to_ascii_lowercase().windows(OWN.len()).any(|w| w == OWN.as_bytes());
        MessageParser::default()
            .parse_headers(head)
            .is_some_and(|m| m.headers().iter().any(|h| signature(h.name().as_str()) && names_ours(h.raw_value())))
    };
    if kept.len() == head.len() || signed() { Cow::Borrowed(raw) } else { Cow::Owned([&kept, rest].concat()) }
}

/// The header `head` without the fields whose name `leaves` says, every line of theirs with them.
fn without_fields(head: &[u8], leaves: fn(&[u8]) -> bool) -> Vec<u8> {
    let (mut kept, mut leaving) = (Vec::with_capacity(head.len()), false);
    for (n, line) in head.split_inclusive(|b| *b == b'\n').enumerate() {
        let text = line.trim_ascii_end();
        let name = text.iter().position(|b| *b == b':').and_then(|colon| text.get(..colon)).filter(|name| !name.is_empty());
        // The first line goes on with nothing, though it begins with a space.
        let folded = n > 0 && line.first().is_some_and(|b| matches!(b, b' ' | b'\t'));
        leaving = match name {
            Some(name) if !folded => leaves(name),
            // More of the field above, folded or badly, whatever is on the line: no blank line is in a header.
            _ => leaving,
        };
        if !leaving {
            kept.extend_from_slice(line);
        }
    }
    kept
}

/// Whether a header, read as a message is, has a field that is its writer's alone.
fn says_private(head: &[u8]) -> bool {
    MessageParser::default().parse_headers(head).is_some_and(|m| m.headers().iter().any(|h| is_private(h.name().as_str().as_bytes())))
}

impl OutAttachment {
    /// A message attached whole ([`given_on`]), from its source.
    pub fn message(name: String, raw: Vec<u8>) -> OutAttachment {
        OutAttachment { name, mime: "message/rfc822".into(), data: given_on(raw), ..Default::default() }
    }
}

/// Whether a file of this type is a message.
pub(crate) fn is_message(mime: &str) -> bool {
    ["message/rfc822", "message/global"].iter().any(|m| mime.eq_ignore_ascii_case(m))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn given(raw: &str) -> String {
        String::from_utf8(given_on(raw.as_bytes().to_vec())).unwrap()
    }

    /// Those fields go, folded or not, whatever their case and their line ends; the rest stays byte for byte:
    /// the other fields, the body though it says the same words, and a message inside it.
    #[test]
    fn who_was_in_blind_copy_is_not_given_on() {
        let raw = "Bcc: Kai <kai@studio.example>,\r\n Lou <lou@studio.example>\r\nFrom: zoe@studio.example\r\nTo: ana@studio.example\r\n\
                   BCC : max@studio.example\r\nX-Quatrelle-Options: {\"copy\":\r\n\t\"Private\"}\r\nSubject: Bcc: the plan\r\n\
                   Resent-Bcc: eva@studio.example\r\nX-Quatrelle: kept\r\n\r\nBcc: said in the text\r\n\r\nX-Quatrelle-Voting: too\r\n";
        let left = "From: zoe@studio.example\r\nTo: ana@studio.example\r\nSubject: Bcc: the plan\r\nX-Quatrelle: kept\r\n\r\n\
                    Bcc: said in the text\r\n\r\nX-Quatrelle-Voting: too\r\n";
        assert_eq!(given(raw), left);
        assert_eq!(given(left), left, "nothing to take off: as it was");
        assert_eq!(given(&raw.replace("\r\n", "\n")), left.replace("\r\n", "\n"));
        let one = "From: zoe@studio.example\rBcc: kai@studio.example\rSubject: Plan\r\rBcc: text\r";
        assert_eq!(given(one), "From: zoe@studio.example\r\nSubject: Plan\r\n\r\nBcc: text\r\n", "carriage returns alone: as it is sent");
        for none in ["", "\r\n", "no header at all", "\r\n\r\nBcc", "Subject: x\r\n\r\nBody\rBcc: y"] {
            assert_eq!(given(none), none);
        }
    }

    /// What a signature covers is under the header, and stays as it was signed.
    #[test]
    fn a_signed_message_keeps_what_is_signed() {
        let signed = "--b\r\nContent-Type: text/plain\r\n\r\nBcc: mine\r\n--b\r\nContent-Type: application/pkcs7-signature\r\n\r\nMIIB\r\n--b--\r\n";
        let head = "From: zoe@studio.example\r\nContent-Type: multipart/signed; boundary=b;\r\n protocol=\"application/pkcs7-signature\"\r\n";
        assert_eq!(given(&format!("Bcc: kai@studio.example\r\n{head}\r\n{signed}")), format!("{head}\r\n{signed}"));
    }

    /// A copy saved in a file keeps who was in blind copy, and loses what Quatrelle notes for itself; every other byte
    /// is as it was, what a signature covers too: the content signed, and a field a server signed.
    #[test]
    fn a_saved_copy_keeps_all_but_quatrelle_s_own_fields() {
        let saved = |raw: &str| String::from_utf8(without_own_fields(raw.as_bytes()).into_owned()).unwrap();
        let body = "\r\n--b\r\nX-Quatrelle-Source: in the text\n\r\n--b--\r\n";
        let head = "Bcc: kai@studio.example\r\nX-Quatrelle: kept\r\nContent-Type: multipart/signed; boundary=b\r\n";
        let own = "X-Quatrelle-Source: reply sample:1:2:INBOX\r\nx-quatrelle-options : {\"a\":\r\n 1}\r\n";
        assert_eq!(saved(&format!("{own}{head}{body}")), format!("{head}{body}"));
        assert_eq!(saved(&format!("{head}{own}{body}")), format!("{head}{body}"));
        for as_it_was in [
            format!("{head}{body}"),
            format!("DKIM-Signature: v=1; h=from:X-Quatrelle-Source:to;\r\n b=AAAA\r\n{own}{head}{body}"),
            "Subject: a\rTo: b@studio.example\n\nBody\rX-Quatrelle-Item: 1".to_string(),
            String::new(),
        ] {
            assert_eq!(saved(&as_it_was), as_it_was);
        }
    }

    /// Hostile, or only badly written: a name with a space or an unprintable character in it, a value that goes on
    /// without the space that says so, a field on the first line though it begins with one, after a blank line, or
    /// behind a lone carriage return, which ends a line once sent.
    #[test]
    fn a_field_written_badly_is_found_all_the_same() {
        for raw in [
            "Bcc\u{0}: kai@studio.example\r\nSubject: Plan\r\n\r\nHi",
            "\u{feff}Bcc: kai@studio.example\r\nSubject: Plan\r\n\r\nHi",
            " Bcc: kai@studio.example\r\nSubject: Plan\r\n\r\nHi",
            "Bcc: lou@studio.example,\r\nkai@studio.example\r\nSubject: Plan\r\n\r\nHi",
            "To: ana@studio.example\r\nBcc: lou@studio.example,\r\n \r\n kai@studio.example\r\nSubject: Plan\r\n\r\nHi",
            "Subject: Plan\rBcc: kai@studio.example\r\n\r\nHi",
            "\r\nBcc: kai@studio.example\r\nSubject: Plan\r\n\r\nHi",
            "Subject: Plan\r\nBcc: kai@studio.example",
            // A form feed alone on its line: no header ends there, and neither does the field.
            "Subject: Plan\r\nBcc: lou@studio.example,\r\n\u{c}\r\n kai@studio.example\r\nTo: ana@studio.example\r\n\r\nHi",
            "Bcc: lou@studio.example,\r\n\u{b}\r\nkai@studio.example\r\nSubject: Plan\r\n\r\nHi",
        ] {
            let left = given(raw);
            assert!(!left.contains("kai@") && left.contains("Subject: Plan"), "{raw:?}: {left:?}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// Whatever a header is made of, nobody in blind copy is read in what is given on, as it is or once sent.
        #[test]
        fn nobody_in_blind_copy_is_ever_read(pieces in proptest::collection::vec(
            prop_oneof![
                Just("Bcc:"), Just(" kai@studio.example"), Just("Subject: x"), Just("\r\n"), Just("\n"), Just("\r"), Just(" "), Just("\t"),
                Just(":"), Just("resent-bcc :"), Just("X-Quatrelle-Item: 1"), Just("a@b.example,"), Just("\u{0}"), Just("From: "), Just("\u{c}"),
            ],
            0..24,
        )) {
            let left = given_on(pieces.concat().into_bytes());
            for sent in [left.clone(), crate::smime::crlf(&left)] {
                let read = MessageParser::default().parse(&sent);
                prop_assert!(read.is_none_or(|m| !m.headers().iter().any(|h| is_private(h.name().as_str().as_bytes()))), "{:?}", String::from_utf8_lossy(&sent));
            }
        }
    }
}
