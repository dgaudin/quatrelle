// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's attachments taken out of it to be sent again: in a forward, a draft opened again, a
//! message taken up as a new one.

use super::*;

/// Attachment `index` to send again (a forward, an Outbox message taken back to change): its
/// bytes as they came ([`attachment_data`]'s), and a text file's type with the charset it names
/// (`text/plain; charset=windows-1252`), so the copy is read as the original was; without it, a
/// file in Latin-1 went out as bare `text/plain` and was read as UTF-8. A message among them goes
/// without what was its writer's alone ([`crate::given_on`]).
pub fn attachment_out(raw: &[u8], index: usize) -> Option<crate::OutAttachment> {
    attachments_out(raw, &[index]).pop()
}

/// [`attachment_out`] for several files from one parse, in the message's order: a message with
/// 200 files is read once, not 200 times.
pub fn attachments_out(raw: &[u8], wanted: &[usize]) -> Vec<crate::OutAttachment> {
    if wanted.is_empty() {
        return Vec::new();
    }
    let wanted: std::collections::BTreeSet<usize> = wanted.iter().copied().collect();
    let Some(m) = MessageParser::default().parse(raw) else { return Vec::new() };
    attached(&m).0.into_iter().filter(|a| wanted.contains(&a.info.index)).map(sent_again).collect()
}

fn sent_again(a: Attached<'_>) -> crate::OutAttachment {
    let sent = a.part.and_then(sent_bytes);
    let charset =
        a.part.filter(|_| sent.is_some() && a.info.mime.starts_with("text/")).and_then(|p| charset_token(p.content_type()?.attribute("charset")?));
    let mime = match charset {
        Some(c) => format!("{}; charset={c}", a.info.mime),
        None => a.info.mime.clone(),
    };
    let data = sent.unwrap_or_else(|| a.data.into_owned());
    let data = if crate::outgoing::is_message(&mime) { crate::given_on(data) } else { data };
    crate::OutAttachment { name: a.info.name, mime, data, ..Default::default() }
}

/// A charset's name as it can go into a `Content-Type`: a token (RFC 2045 §5.1) of at most 64
/// bytes, so it can't add to the header it goes into.
fn charset_token(c: &str) -> Option<&str> {
    let c = c.trim().trim_matches('"');
    let ok = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`{|}~".contains(&b);
    (!c.is_empty() && c.len() <= 64 && c.bytes().all(ok)).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Taken in one go, each file is what it is taken alone, in the message's order; one the
    /// message doesn't have, or named twice, changes nothing.
    #[test]
    fn several_files_come_out_as_each_alone() {
        let raw = b"MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"M\"\r\n\r\n--M\r\nContent-Type: text/plain\r\n\r\nHi\r\n\
--M\r\nContent-Type: text/plain; charset=iso-8859-1\r\nContent-Disposition: attachment; filename=\"a.txt\"\r\nContent-Transfer-Encoding: 8bit\r\n\r\ncaf\xe9\r\n\
--M\r\nContent-Type: application/pdf; name=\"b.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERg==\r\n\
--M\r\nContent-Type: image/png\r\nContent-Disposition: attachment; filename=\"c.png\"\r\n\r\nPNG\r\n--M--\r\n";
        let all = attachments_out(raw, &[2, 0, 1, 1, 99]);
        assert_eq!(all.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["a.txt", "b.pdf", "c.png"]);
        for (i, a) in all.iter().enumerate() {
            assert_eq!(Some(a), attachment_out(raw, i).as_ref());
        }
        assert_eq!((all[0].mime.as_str(), all[0].data.as_slice()), ("text/plain; charset=iso-8859-1", b"caf\xe9".as_slice()));
        assert_eq!(all[1].data, b"%PDF");
        assert!(attachments_out(raw, &[]).is_empty() && attachment_out(raw, 3).is_none() && attachments_out(b"", &[0]).is_empty());
    }
}
