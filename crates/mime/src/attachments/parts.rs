// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What Quatrelle reads of mail-parser's parts: the files a message carries, a part's text and
//! bytes, and its header fields as written.

use std::borrow::Cow;

use mail_parser::{Charset, DecodeProblems, Encoding, MessagePart, MessageRef, PartKind, PartRole};

/// The parts of `m` (not those of the messages attached to it) the attachment bar lists, in the
/// order they come: mail-parser's attachments (RFC 8621), and also a picture, sound or video the
/// body shows in both its text and HTML versions, which RFC 8621 leaves out of the attachments
/// but which the reading pane finds its `cid:` pictures among, and a part in no list at all, so
/// nothing a message carries goes unseen.
pub(crate) fn files_of<'m>(m: MessageRef<'m>) -> impl Iterator<Item = MessagePart<'m>> {
    m.parts().filter(|p| p.is_attachment() || matches!(p.role(), PartRole::MediaBody | PartRole::Dropped))
}

/// A part's bytes as the reading pane takes them: a text part's text (read as [`read_text`]
/// reads it, as UTF-8), any other's bytes with the transfer encoding undone (an attached
/// message's source), and nothing for a multipart.
pub(crate) fn contents<'m>(p: MessagePart<'m>) -> Cow<'m, [u8]> {
    match p.kind() {
        PartKind::Text | PartKind::Html => match read_text(&p, text_bytes(p)) {
            Cow::Borrowed(t) => Cow::Borrowed(t.as_bytes()),
            Cow::Owned(t) => Cow::Owned(t.into_bytes()),
        },
        PartKind::Multipart => Cow::Borrowed(&[]),
        PartKind::Binary | PartKind::InlineBinary => padded_base64(p).map_or_else(|| p.decoded(), Cow::Owned),
        PartKind::Message(_) => p.decoded(),
    }
}

/// A base64 part's bytes when something follows its padding: base64 ends there (RFC 2045: "="
/// is used only at the end of the data), and what follows isn't the part's (a footer a mail
/// gateway writes into the message's last part, "Scanned by …"). mail-parser decoded on past
/// it, and the footer's letters came out at the end of the file (#260). `None` for any other
/// part, which mail-parser decodes as it is.
pub(crate) fn padded_base64(p: MessagePart<'_>) -> Option<Vec<u8>> {
    if p.encoding() != Encoding::Base64 {
        return None;
    }
    let raw = p.raw_body();
    let pad = raw.iter().position(|&b| b == b'=')?;
    let end = pad + raw.get(pad..)?.iter().take(2).take_while(|&&b| b == b'=').count();
    // Nothing after the padding but line ends, or more base64 (a program that writes it in
    // padded pieces, one after another): mail-parser's own reading is right. Words, with their
    // spaces and stops, aren't base64.
    let base64_line = |line: &[u8]| line.trim_ascii().iter().all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    if raw.get(end..)?.split(|&b| b == b'\n').all(base64_line) {
        return None;
    }
    // Words before it too: never base64 (text sent as base64 by mistake, which mail-parser's
    // reading, or its source, shows best).
    if !raw.get(..end)?.split(|&b| b == b'\n').all(base64_line) {
        return None;
    }
    let clean: Vec<u8> = raw.get(..end)?.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
    encodify::base64::LENIENT.decode(&clean).ok()
}

/// What a part says ASCII is called (`us-ascii` and its other names), which mail-parser reads as
/// Windows-1252, as browsers do.
const ASCII_NAMES: [&str; 12] = [
    "us-ascii",
    "us_ascii",
    "ascii",
    "ansi_x3.4-1968",
    "ansi_x3.4-1986",
    "iso-ir-6",
    "iso646-us",
    "iso_646.irv:1991",
    "us",
    "ibm367",
    "cp367",
    "csascii",
];

/// The charset a text part's `bytes` are read in: the one it names (UTF-8 when it names none, or
/// one unknown), except that a part said to be ASCII whose bytes aren't, but are UTF-8, is read as
/// UTF-8: a newsletter said `us-ascii` and wrote « répondre » in UTF-8, which came out
/// « rÃ©pondre ». Bytes that aren't UTF-8 either are read as they were.
fn charset_of(p: &MessagePart<'_>, bytes: &[u8]) -> Charset {
    let label = p.content_type().and_then(|c| c.attribute("charset")).map(str::trim);
    let named = label.and_then(|c| Charset::from_label(c.as_bytes())).unwrap_or_default();
    let ascii = label.is_some_and(|l| ASCII_NAMES.iter().any(|a| l.eq_ignore_ascii_case(a)));
    if ascii && !bytes.is_ascii() && std::str::from_utf8(bytes).is_ok() { Charset::Utf8 } else { named }
}

/// A text or HTML part's text, the transfer encoding undone and read as [`read_text`] reads it
/// (mail-parser's `text()` reads it in its charset, else as UTF-8); `None` for other parts.
pub(crate) fn part_text<'m>(p: MessagePart<'m>) -> Option<Cow<'m, str>> {
    if !p.is_text() {
        return None;
    }
    Some(read_text(&p, p.decoded()))
}

/// A text part's bytes, its transfer encoding undone, as text: in the charset [`charset_of`]
/// gives; read as UTF-8 (said to be, or saying nothing, or naming a charset unknown), any byte
/// that isn't part of UTF-8 as Windows-1252 ([`utf8_or_1252`]).
fn read_text<'a>(p: &MessagePart<'_>, bytes: Cow<'a, [u8]>) -> Cow<'a, str> {
    match (charset_of(p, &bytes), bytes) {
        (Charset::Utf8, Cow::Borrowed(b)) => utf8_or_1252(b),
        (Charset::Utf8, Cow::Owned(b)) => Cow::Owned(String::from_utf8(b).unwrap_or_else(|e| utf8_or_1252(e.as_bytes()).into_owned())),
        (c, Cow::Borrowed(b)) => c.decode(b),
        (c, Cow::Owned(b)) => Cow::Owned(c.decode_owned(b)),
    }
}

/// Bytes read as UTF-8 that aren't all UTF-8: what is UTF-8 kept, each byte that isn't read as
/// Windows-1252 (which reads Latin-1 too; its five bytes without a character as Windows reads
/// them, [`super::decode_code_page`]), rather than as « � ». Webmail set to a French charset
/// sent it said to be UTF-8, or saying nothing; and a server's text version of an HTML message
/// was seen to mix the two, its title in UTF-8 and the letters the HTML names (`&eacute;`) as
/// Latin-1 bytes: the list's preview, read from it, showed « test éàç ����� » where the reading
/// pane, from the HTML, showed « éèàçê ». UTF-8 comes back as it is, borrowed.
pub(crate) fn utf8_or_1252(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(bytes.len().saturating_add(bytes.len() / 2));
    let mut rest = bytes;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.push_str(text);
                break;
            }
            Err(e) => {
                let (good, bad) = rest.split_at_checked(e.valid_up_to()).unwrap_or((rest, &[]));
                out.push_str(&String::from_utf8_lossy(good));
                // The bytes no UTF-8 character starts with or goes on with (one to three), or,
                // at the end, what is left of one cut short.
                let n = e.error_len().unwrap_or(bad.len());
                let (odd, after) = bad.split_at_checked(n).unwrap_or((bad, &[]));
                out.push_str(&super::decode_code_page(odd, 1252));
                rest = after;
            }
        }
    }
    Cow::Owned(out)
}

/// The `index`-th part of a message's text body as text (an HTML part made text), as
/// mail-parser's `body_text`, each read by [`part_text`].
pub(crate) fn body_text<'m>(m: MessageRef<'m>, index: usize) -> Option<Cow<'m, str>> {
    let p = m.text_body().nth(index)?;
    match p.kind() {
        PartKind::Text => part_text(p),
        PartKind::Html => part_text(p).map(|h| Cow::Owned(mail_parser::html_to_text(&h))),
        _ => None,
    }
}

/// The `index`-th part of a message's HTML body as HTML (a text part made HTML), as
/// mail-parser's `body_html`, each read by [`part_text`].
pub(crate) fn body_html<'m>(m: MessageRef<'m>, index: usize) -> Option<Cow<'m, str>> {
    let p = m.html_body().nth(index)?;
    match p.kind() {
        PartKind::Html => part_text(p),
        PartKind::Text => part_text(p).map(|t| Cow::Owned(mail_parser::text_to_html(&t))),
        _ => None,
    }
}

/// A text part's bytes, the transfer encoding undone. One whose base64 can't be read is its
/// source as it came: text sent as base64 by mistake stays readable (mail-parser decodes what
/// it can of it, passing over what isn't base64, which turns such text into noise).
fn text_bytes(p: MessagePart<'_>) -> Cow<'_, [u8]> {
    // A footer after its padding isn't the text's, nor a sign it was never base64.
    if let Some(bytes) = padded_base64(p) {
        return Cow::Owned(bytes);
    }
    if p.encoding() != Encoding::Base64 {
        return p.decoded();
    }
    match p.decoded_checked() {
        (_, problems) if problems.contains(DecodeProblems::MALFORMED_TRANSFER_ENCODING) => Cow::Borrowed(p.raw_body()),
        (bytes, _) => bytes,
    }
}

/// A text file's bytes as they were sent, only the transfer encoding undone: [`contents`] gives
/// a `text/*` part as text, read in its charset or, with none, as UTF-8 with any other byte
/// replaced, so a file in Latin-1 or Windows-1252 would be saved changed. `None` for other
/// parts, whose bytes are already these.
pub(crate) fn sent_bytes(p: MessagePart<'_>) -> Option<Vec<u8>> {
    p.is_text().then(|| text_bytes(p).into_owned())
}

/// The value of a message's last `name` header field as written (folding and all), when it is
/// UTF-8.
pub(crate) fn header_raw<'m>(m: MessageRef<'m>, name: &str) -> Option<&'m str> {
    m.headers().get(name).and_then(|h| std::str::from_utf8(h.raw_value()).ok())
}

/// How much of a message's header is read for what the receiving server wrote in it.
const SERVER_HEADER_MAX: usize = 256 << 10;

/// Whether an `Authentication-Results` field of `raw`'s header (RFC 8601) says the message
/// failed its sender's domain's check (`dmarc=fail`). Only a failure is read: anyone on the way
/// can write a pass, and a failure added by the sender only works against them.
pub(crate) fn dmarc_failed(raw: &[u8]) -> bool {
    let head = String::from_utf8_lossy(raw.get(..raw.len().min(SERVER_HEADER_MAX)).unwrap_or_default());
    let says_so = |field: &str| {
        let f: String = field.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
        f.starts_with("authentication-results:") && f.contains("dmarc=fail")
    };
    let mut field = String::new();
    for line in head.lines() {
        if line.is_empty() {
            break;
        }
        if !line.starts_with([' ', '\t']) {
            if says_so(&field) {
                return true;
            }
            field.clear();
        }
        field.push_str(line);
    }
    says_so(&field)
}

#[cfg(test)]
mod tests;
