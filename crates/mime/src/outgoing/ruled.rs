// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the mail rules read of a message's source ([`ruled`]), and what they send by themselves.
//!
//! A program that answers or forwards by itself may answer another: RFC 3834 says how not to. Its
//! own messages say so (`Auto-Submitted`), nothing is sent for one that says so, that a list or a
//! bulk mailer sent, that reports on another, or that came with no address to answer to. A
//! message redirected keeps its own header (RFC 5322 §3.6.6 adds `Resent-…` before it), so who
//! redirected it is noted beside, in an `X-Loop` field as mail filters have long written it: seen
//! again, it isn't sent on again.

use mail_parser::MessageParser;
use quatrelle_model::organize::Source;
use quatrelle_model::{MessageKind, Smime};

use super::*;

/// How much of a header is read for the rules, and how many of its fields.
const HEAD_MAX: usize = 256 << 10;
const FIELDS_MAX: usize = 500;

/// What a rule reads of a message's source.
#[derive(Clone, Debug, Default)]
pub struct Ruled {
    /// What its conditions look at.
    pub source: Source,
    /// Written by a program, sent in bulk, or a report: nothing is sent for it.
    pub automatic: bool,
    /// The addresses that sent it on already by a rule.
    pub passed_by: Vec<String>,
    /// Where an automatic answer goes (`Return-Path`, RFC 3834 §4), when it says; the empty one of
    /// a bounce makes it [`Ruled::automatic`].
    pub return_path: Option<String>,
    /// Its sender asks for no automatic answer (`X-Auto-Response-Suppress`, [MS-OXCMAIL]).
    pub no_answer: bool,
    /// Its text can't be read as it came (encrypted, or signed in one piece).
    pub sealed: bool,
    /// The message as it was read, so that a rule that quotes it needn't read it again.
    pub parsed: Option<Parsed>,
}

/// The fields of a header, unfolded: name and value as they came; whether there are more than
/// were read.
fn fields(raw: &[u8]) -> (Vec<(String, Vec<u8>)>, bool) {
    let whole = crate::header_end(raw).map_or(raw.len(), |b| b.start);
    let end = whole.min(HEAD_MAX);
    let mut cut = whole > end;
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for line in raw.get(..end).unwrap_or_default().split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        match line.first() {
            None => {}
            Some(b' ' | b'\t') => {
                if let Some((_, value)) = out.last_mut() {
                    value.extend_from_slice(line);
                }
            }
            Some(_) if out.len() >= FIELDS_MAX => {
                cut = true;
                break;
            }
            Some(_) => {
                if let Some(colon) = line.iter().position(|b| *b == b':') {
                    let (name, value) = line.split_at(colon);
                    out.push((String::from_utf8_lossy(name).trim().to_string(), value.get(1..).unwrap_or_default().to_vec()));
                }
            }
        }
    }
    (out, cut)
}

/// A field's value as it reads: its encoded words (RFC 2047) decoded.
fn decoded(value: &[u8]) -> String {
    if value.windows(2).any(|w| w == b"=?") {
        let field = [b"Subject:".as_slice(), value, b"\r\n\r\n"].concat();
        if let Some(said) = MessageParser::default().parse_headers(field.as_slice()).and_then(|m| m.subject().map(str::to_string)) {
            return said;
        }
    }
    String::from_utf8_lossy(value).into_owned()
}

/// What the rules read of a message, from its source; `None` when it isn't one.
pub fn ruled(raw: &[u8]) -> Option<Ruled> {
    let m = MessageParser::default().parse(raw)?;
    let (fields, cut) = fields(raw);
    let headers: Vec<(String, String)> = fields.into_iter().map(|(n, v)| (n, decoded(&v))).collect();
    let all = |name: &str| headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()).collect::<Vec<_>>();
    let any = |name: &str, f: &dyn Fn(&str) -> bool| all(name).iter().any(|v| f(&v.to_ascii_lowercase()));
    let kind = crate::message_kind(raw);
    let content = m.root_part().content_type();
    let smime = content.map_or(Smime::None, |c| {
        let said = |k: &str| c.attribute(k);
        Smime::from_content_type(c.ctype(), c.subtype().unwrap_or_default(), said("protocol"), said("smime-type"), said("name"))
    });
    let sealed = smime == Smime::Encrypted || (smime == Smime::Signed && !content.is_some_and(|c| c.ctype().eq_ignore_ascii_case("multipart")));
    // Encrypted in its text (inline PGP): what is there to read isn't what it says.
    let parsed = crate::parse(raw);
    let readable = parsed.as_ref().filter(|_| !sealed);
    let armored = readable.is_some_and(|p| p.text.contains("-----BEGIN PGP MESSAGE-----"));
    let source = Source::new(readable.filter(|_| !armored).map(|p| p.text.as_str()), &headers, kind);
    // What is sealed says nothing of the files in it.
    let files = (smime != Smime::Encrypted && !armored).then(|| crate::attachments::has_real_attachments(&m));
    let paths = all("Return-Path");
    let path = paths.first().map(|p| p.trim_matches(|c: char| c == '<' || c == '>' || c.is_whitespace()).to_string());
    let machine = !matches!(kind, MessageKind::Unknown | MessageKind::Plain | MessageKind::MeetingRequest)
        || any("Auto-Submitted", &|v| !v.is_empty() && v.split(';').next().is_none_or(|v| v.trim() != "no"))
        || any("Precedence", &|v| matches!(v, "bulk" | "list" | "junk" | "auto_reply"))
        || any("X-Autoreply", &|v| !v.is_empty() && v != "no")
        || headers.iter().any(|(n, v)| n.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("list-")) && !v.trim().is_empty())
        || path.as_deref() == Some("");
    Some(Ruled {
        source: source.with(cut, files),
        // More of a header than is read may say that a program wrote it: it's taken to.
        automatic: machine || cut || crate::attachments::is_report(&m),
        passed_by: all("X-Loop"),
        return_path: path.filter(|p| p.contains('@') && !p.contains(char::is_whitespace)),
        no_answer: any("X-Auto-Response-Suppress", &|v| v.split(',').any(|w| matches!(w.trim(), "all" | "autoreply" | "oof"))),
        sealed: sealed || armored,
        parsed,
    })
}

/// An address as a field holds it, without what would end the line or the field.
fn plain(address: &str) -> String {
    address.trim().chars().filter(|c| !c.is_control() && !c.is_whitespace() && !matches!(c, '<' | '>' | ',' | ';')).collect()
}

/// A message built here, marked as one a rule sends (RFC 3834 §5): `auto-replied` for an
/// answer, else `auto-generated`.
pub fn sent_by_rule(raw: &[u8], from: &str, answer: bool) -> Vec<u8> {
    let kind = if answer { "auto-replied" } else { "auto-generated" };
    [format!("Auto-Submitted: {kind}\r\nX-Loop: {}\r\n", plain(from)).as_bytes(), raw].concat()
}

/// `raw` sent on by a rule of `from` to `to`, as it came (RFC 5322 §3.6.6): who sends it on
/// before its own header, of which only what its last servers and Quatrelle noted for its reader
/// goes ([`given_on`], `Return-Path`, `Delivered-To`).
pub fn redirected(raw: Vec<u8>, from: &str, to: &[String], date: i64, message_id: &str) -> Vec<u8> {
    let raw = given_on(crate::smime::crlf(&raw));
    let end = crate::header_end(&raw).map_or(raw.len(), |b| b.start);
    let (head, rest) = raw.split_at(end.min(raw.len()));
    let mut out = Vec::with_capacity(raw.len().saturating_add(500));
    let to: Vec<String> = to.iter().map(|a| plain(a)).filter(|a| !a.is_empty()).collect();
    let mut dated = Vec::new();
    let date = mail_builder::headers::date::Date::new(date.max(0));
    mail_builder::headers::Header::write_header(&date, &mut dated, 13);
    out.extend_from_slice(format!("X-Loop: {}\r\nResent-Date: ", plain(from)).as_bytes());
    out.extend_from_slice(dated.trim_ascii());
    out.extend_from_slice(
        format!("\r\nResent-From: {}\r\nResent-To: {}\r\nResent-Message-ID: <{}>\r\n", plain(from), to.join(",\r\n "), plain(message_id)).as_bytes(),
    );
    let mut leaving = false;
    for line in head.split_inclusive(|b| *b == b'\n') {
        if !line.first().is_some_and(|b| matches!(b, b' ' | b'\t')) {
            let name = line.split(|b| *b == b':').next().unwrap_or_default().trim_ascii();
            leaving = [b"return-path".as_slice(), b"delivered-to"].iter().any(|n| name.eq_ignore_ascii_case(n)) || line.starts_with(b"From ");
        }
        if !leaving {
            out.extend_from_slice(line);
        }
    }
    out.extend_from_slice(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn told(head: &str) -> Ruled {
        ruled(format!("From: ann@example.org\r\nTo: me@example.com\r\n{head}Subject: Hi\r\n\r\nHello there\r\n").as_bytes()).unwrap()
    }

    /// Nothing is sent for mail a program, a list or a bounce wrote (RFC 3834 §2).
    #[test]
    fn automatic_mail_is_told_from_someones() {
        for head in ["", "Auto-Submitted: no\r\n", "Return-Path: <ann@example.org>\r\n", "Precedence: first-class\r\n"] {
            assert!(!told(head).automatic, "{head}");
        }
        for head in [
            "Auto-Submitted: auto-replied\r\n",
            "auto-submitted:\r\n auto-generated; type=x\r\n",
            "List-Id: <news.example.org>\r\n",
            "List-Post: <mailto:news@example.org>\r\n",
            "Precedence: bulk\r\n",
            "Return-Path: <>\r\n",
            "Content-Type: multipart/report; report-type=delivery-status; boundary=x\r\n",
        ] {
            assert!(told(head).automatic, "{head}");
        }
        assert!(told("X-Auto-Response-Suppress: DR, OOF, AutoReply\r\n").no_answer);
        assert_eq!(told("X-Loop: Me@example.com\r\n").passed_by, ["Me@example.com"]);
        assert_eq!(told("Return-Path: <bounce@example.org>\r\n").return_path.as_deref(), Some("bounce@example.org"));
    }

    /// What a header says past what is read of it isn't known: it isn't taken for not said, and
    /// nothing is sent for such a message.
    #[test]
    fn a_header_too_long_to_read_is_not_taken_for_a_short_one() {
        use quatrelle_model::organize::{Condition, Seen};
        let m = Summary::default();
        let look = |r: &Ruled, value: &str| {
            Condition::Header { name: "X-Team".into(), any: vec![value.into()] }.judge(&Seen { source: Some(&r.source), ..Seen::of(&m) })
        };
        for long in ["X-Fill: 1\r\n".repeat(FIELDS_MAX), format!("X-Fill: {}\r\n", "a".repeat(HEAD_MAX))] {
            let r = told(&format!("X-Team: art\r\n{long}Auto-Submitted: auto-replied\r\n"));
            assert!(r.automatic);
            assert_eq!((look(&r, "art"), look(&r, "sound")), (Some(true), None));
        }
        let short = told("X-Team: art\r\n");
        assert_eq!((look(&short, "sound"), short.automatic), (Some(false), false));
    }

    /// Encrypted, its text isn't known: neither there nor not there.
    #[test]
    fn a_sealed_text_is_not_taken_for_an_empty_one() {
        use quatrelle_model::organize::{Condition, Seen};
        let looks = |r: &Ruled| {
            let m = Summary::default();
            Condition::Body(vec!["hello".into()]).judge(&Seen { source: Some(&r.source), ..Seen::of(&m) })
        };
        assert_eq!(looks(&told("")), Some(true));
        assert_eq!(looks(&told("Content-Type: application/pkcs7-mime; smime-type=enveloped-data; name=smime.p7m\r\n")), None);
        let pgp = ruled(b"From: a@example.org\r\n\r\n-----BEGIN PGP MESSAGE-----\r\n\r\nabc\r\n-----END PGP MESSAGE-----\r\n").unwrap();
        assert!(pgp.sealed && looks(&pgp).is_none());
        // A header's encoded words are read as they're shown.
        let m = Summary::default();
        let kept = told("X-Team: =?utf-8?q?=C3=89quipe?=\r\n");
        let header = Condition::Header { name: "x-team".into(), any: vec!["équipe".into()] };
        assert_eq!(header.judge(&Seen { source: Some(&kept.source), ..Seen::of(&m) }), Some(true));
    }

    /// Redirected as it came, its own header after who sends it on; whoever was in blind copy and
    /// what its servers noted stay here, and it's known when it comes back.
    #[test]
    fn a_redirected_message_keeps_its_own_header() {
        let raw =
            b"Return-Path: <ann@example.org>\r\nFrom: ann@example.org\r\nTo: me@example.com\r\nBcc: kai@example.org\r\nSubject: Hi\r\n\r\nHello\r\n";
        let out = redirected(raw.to_vec(), "me@example.com", &["zoe@example.org\r\nBcc: x@example.org".into()], 0, "id@example.com");
        let s = String::from_utf8(out.clone()).unwrap();
        assert!(s.starts_with("X-Loop: me@example.com\r\nResent-Date: Thu, 1 Jan 1970"), "{s}");
        assert!(s.contains("Resent-To: zoe@example.orgBcc:x@example.org\r\n"), "no field of its own: {s}");
        assert!(s.ends_with("From: ann@example.org\r\nTo: me@example.com\r\nSubject: Hi\r\n\r\nHello\r\n"), "{s}");
        assert_eq!(ruled(&out).unwrap().passed_by, ["me@example.com"]);
        assert!(ruled(&sent_by_rule(raw, "me@example.com", true)).unwrap().automatic);
    }

    proptest! {
        #[test]
        fn anything_is_read_and_sent_on(raw in proptest::collection::vec(any::<u8>(), 0..2048), to in ".{0,40}") {
            let _ = ruled(&raw);
            let out = redirected(raw, "me@example.com", &[to], 0, "id@example.com");
            prop_assert!(out.starts_with(b"X-Loop: me@example.com\r\nResent-Date: "));
        }
    }
}
