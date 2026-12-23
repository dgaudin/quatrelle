// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether a copy of a message that a server made again is protected as the original: the same
//! bytes signed with the same signature, the same encrypted content. A signature holds only then.

use super::pgp::{self, Protection as Pgp};
use super::{Kind, Protection, RAW_MAX, crlf, fields, head_kind, protection, split};

/// Whether `copy` is signed or encrypted as `raw` is, down to the bytes; true when neither is.
/// A text that holds a PGP block is compared as sent, its line ends and its last ones aside.
pub fn same_protection(raw: &[u8], copy: &[u8]) -> bool {
    // Neither reader looks at one so large: nothing would say it is protected.
    if raw.len() > RAW_MAX || copy.len() > RAW_MAX {
        return false;
    }
    match (protection(raw), protection(copy)) {
        (Protection::None, Protection::None) => match (pgp::protection(raw), pgp::protection(copy)) {
            (Pgp::Inline { body, .. }, Pgp::Inline { body: there, .. }) => crlf(&body).trim_ascii_end() == crlf(&there).trim_ascii_end(),
            (here, there) => here == there,
        },
        (here, there) => here == there,
    }
}

/// Whether a message's own header says it is signed or encrypted as a whole, whatever the protocol
/// and whether or not [`protection`] and [`pgp::protection`] can read it: a server that makes it
/// again from its text and files loses that. Any of its `Content-Type` fields counts, as another
/// program may go by another one.
pub fn says_protected(raw: &[u8]) -> bool {
    if head_kind(raw) != Kind::None {
        return true;
    }
    fields(split(raw).0).into_iter().filter(|(n, _)| n == "content-type").any(|(_, field)| {
        let text = String::from_utf8_lossy(&field).to_ascii_lowercase();
        let kind: String = text.split_once(':').map_or("", |(_, v)| v).split(';').next().unwrap_or_default().split_whitespace().collect();
        matches!(kind.as_str(), "multipart/signed" | "multipart/encrypted" | "application/pkcs7-mime" | "application/x-pkcs7-mime")
    })
}

/// The value of the first header field `name` of a message's own header, its folded lines as one;
/// `None` past `max` bytes.
pub fn header_field(raw: &[u8], name: &str, max: usize) -> Option<String> {
    let (head, _) = split(raw);
    let (_, field) = fields(head).into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name))?;
    let text = String::from_utf8(field).ok()?.replace("\r\n", "");
    let value = text.split_once(':')?.1.trim();
    (value.len() <= max).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_says_it_whatever_the_rest_is() {
        let says = |ct: &str| says_protected(format!("Subject: Hi\r\n{ct}\r\n\r\nContent-Type: multipart/signed\r\n").as_bytes());
        for ct in [
            "Content-Type: multipart/signed; boundary=b",
            "content-type:\r\n Multipart/Encrypted;\r\n protocol=\"application/x-other\"",
            "Content-Type: application/pkcs7-mime",
            "Content-Type: application/octet-stream; name=smime.p7m",
            "Content-Type: text/plain\r\nContent-Type: multipart/signed; boundary=b",
        ] {
            assert!(says(ct), "{ct}");
        }
        for ct in ["X-Any: 1", "Content-Type: multipart/mixed; boundary=\"multipart/signed\"", "Autocrypt: addr=zoe@studio.example", "Content-Type"] {
            assert!(!says(ct), "{ct}");
        }
        assert!(!says_protected(b""));
    }

    fn signed(text: &str, signature: &str) -> Vec<u8> {
        format!(
            "Subject: Hi\r\nMIME-Version: 1.0\r\nContent-Type: multipart/signed;\r\n protocol=\"application/pkcs7-signature\"; boundary=b\r\n\r\n\
             --b\r\n\r\n{text}\r\n--b\r\nContent-Type: application/pkcs7-signature\r\nContent-Transfer-Encoding: base64\r\n\r\n{signature}\r\n--b--\r\n"
        )
        .into_bytes()
    }

    #[test]
    fn a_signature_is_the_same_to_the_byte() {
        let one = signed("Hello.", "AQID");
        assert!(same_protection(&one, &signed("Hello.", "AQID")));
        assert!(!same_protection(&one, &signed("Hello. ", "AQID")), "a space more");
        assert!(!same_protection(&one, &signed("Hello.", "AQIE")));
        assert!(!same_protection(&one, b"Subject: Hi\r\n\r\nHello.\r\n"), "no longer signed");
        assert!(same_protection(b"Subject: Hi\r\n\r\nHello.\r\n", b"Subject: Other\r\n\r\nBye.\r\n"), "neither is");
    }

    #[test]
    fn a_text_signed_in_itself_may_have_other_line_ends() {
        let text = |body: &str| format!("Subject: Hi\r\n\r\n-----BEGIN PGP SIGNED MESSAGE-----\n\n{body}\n").into_bytes();
        assert!(same_protection(&text("Hello.\nBye."), &text("Hello.\r\nBye.\r\n\r\n")));
        assert!(!same_protection(&text("Hello.\nBye."), &text("Hello. Bye.")));
        assert!(!same_protection(&text("Hello."), b"Subject: Hi\r\n\r\nHello.\r\n"));
    }

    #[test]
    fn a_header_field_is_read_from_the_messages_own_header() {
        let one = signed("Thread-Index: no", "AQID");
        assert_eq!(
            header_field(&one, "content-type", 200).as_deref(),
            Some("multipart/signed; protocol=\"application/pkcs7-signature\"; boundary=b")
        );
        assert_eq!(header_field(&one, "Content-Type", 20), None);
        assert_eq!(header_field(&one, "Thread-Index", 200), None);
        assert_eq!(header_field(b"", "Subject", 200), None);
    }
}
