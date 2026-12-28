// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What [`crate::parse`] leaves out of a message, for a form that has to keep it all (Outlook's
//! `.msg`): who sent it for someone else, every To and Cc field when there are several, names
//! without an address, the conversation's marks, and the texts after the one read as its body.

use std::collections::HashSet;

use super::*;

/// What [`crate::parse`] leaves out of a message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// `Sender`: who sent it for whom it is from.
    pub sender: Option<EmailAddress>,
    /// The people of every `To`, `Cc` and `Bcc` field, those with a name alone too.
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    /// `Thread-Index`, decoded, and `Thread-Topic`.
    pub thread_index: Vec<u8>,
    pub thread_topic: String,
    /// The texts after the body's (a list's footer, what Apple Mail writes after a picture), as
    /// the files Exchange makes of them (`ATT00001.txt`), in UTF-8.
    pub texts: Vec<OutAttachment>,
    /// It has more parts, one in another, than are read: what comes after isn't in any of them.
    pub cut: bool,
}

/// What [`crate::parse`] leaves out of the message in `raw`.
pub fn left_out(raw: &[u8]) -> Option<LeftOut> {
    let m = MessageParser::default().parse(raw)?;
    let field = |name: &str| m.headers().get(name).and_then(|h| h.value().as_text()).unwrap_or_default().trim().to_string();
    let index: Vec<u8> = field("Thread-Index").bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    Some(LeftOut {
        sender: addrs(m.sender()).into_iter().next(),
        to: m.all_to().flat_map(|l| addrs_with_names(Some(l))).collect(),
        cc: m.all_cc().flat_map(|l| addrs_with_names(Some(l))).collect(),
        bcc: m.all_bcc().flat_map(|l| addrs_with_names(Some(l))).collect(),
        thread_index: encodify::base64::LENIENT.decode(&index).unwrap_or_default(),
        thread_topic: field("Thread-Topic"),
        texts: later_texts(&m),
        cut: m.parts().any(|p| p.flags().contains(mail_parser::PartFlags::LIMIT_REACHED)),
    })
}

/// The texts of `m` that are neither the body read (the first text and the first HTML) nor
/// among its files.
fn later_texts(m: &Message<'_>) -> Vec<OutAttachment> {
    let body = [m.text_body().next(), m.html_body().next()];
    let mut seen: HashSet<_> = body.into_iter().flatten().chain(files_of(m.root())).map(|p| p.id()).collect();
    let mut out: Vec<OutAttachment> = Vec::new();
    for p in m.text_body().chain(m.html_body()) {
        if !seen.insert(p.id()) {
            continue;
        }
        let Some(text) = part_text(p).filter(|t| !t.trim().is_empty()) else { continue };
        let (mime, ext) = if is_html(&p) { ("text/html", "htm") } else { ("text/plain", "txt") };
        let name = p.attachment_name().map_or_else(|| format!("ATT{:05}.{ext}", out.len() + 1), str::to_string);
        // UTF-8's mark: what the part said of its charset doesn't go with a file.
        let mark = if text.is_ascii() { "" } else { "\u{feff}" };
        out.push(OutAttachment { name, mime: mime.into(), data: format!("{mark}{text}").into_bytes(), ..Default::default() });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texts_after_the_body_and_every_recipient_are_kept() {
        let raw = "From: Ana <ana@studio.example>\r\nSender: Desk <desk@studio.example>\r\nTo: ben@studio.example\r\nTo: Carol <carol@studio.example>\r\n\
            Cc: Dan <dan@studio.example>\r\nCc: The team\r\nThread-Topic: Plans\r\nThread-Index: AQHb\r\n MTIz\r\nMIME-Version: 1.0\r\n\
            Content-Type: multipart/mixed; boundary=b\r\n\r\n\
            --b\r\nContent-Type: multipart/alternative; boundary=c\r\n\r\n--c\r\nContent-Type: text/plain\r\n\r\nFirst\r\n\
            --c\r\nContent-Type: text/html\r\n\r\n<p>First</p>\r\n--c--\r\n\
            --b\r\nContent-Type: image/png; name=a.png\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0K\r\n\
            --b\r\nContent-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nR=E9ponse\r\n\
            --b\r\nContent-Type: text/html\r\n\r\n<p>Last</p>\r\n\
            --b\r\nContent-Type: text/plain; name=notes.txt\r\nContent-Disposition: attachment\r\n\r\na file\r\n--b--\r\n";
        let l = left_out(raw.as_bytes()).unwrap();
        assert_eq!(l.sender.map(|s| s.email).as_deref(), Some("desk@studio.example"));
        assert_eq!(l.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["ben@studio.example", "carol@studio.example"]);
        assert_eq!(l.cc.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Dan", "The team"]);
        assert_eq!((l.thread_topic.as_str(), l.thread_index.as_slice()), ("Plans", &[1, 1, 219, 49, 50, 51][..]));
        let texts: Vec<_> = l.texts.iter().map(|t| (t.name.as_str(), t.mime.as_str(), String::from_utf8_lossy(&t.data).trim().to_string())).collect();
        assert_eq!(texts, [("ATT00001.txt", "text/plain", "\u{feff}Réponse".to_string()), ("ATT00002.htm", "text/html", "<p>Last</p>".to_string())]);
        // An ordinary message leaves nothing out.
        let plain = left_out(b"From: a@studio.example\r\nTo: b@studio.example\r\n\r\nHello\r\n").unwrap();
        assert_eq!((plain.texts.len(), plain.sender, plain.to.len(), plain.cut), (0, None, 1, false));
    }

    #[test]
    fn a_message_with_more_parts_than_are_read_says_so() {
        let with = |parts: usize| {
            let part = "--b\r\nContent-Type: message/rfc822\r\n\r\nSubject: x\r\n\r\nHi\r\n";
            format!("Content-Type: multipart/mixed; boundary=b\r\n\r\n{}--b--\r\n", part.repeat(parts))
        };
        assert!(!left_out(with(1_000).as_bytes()).unwrap().cut);
        assert!(left_out(with(6_000).as_bytes()).unwrap().cut);
    }
}
