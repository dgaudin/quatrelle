// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Reading cards: every card in a text, its fields read and the rest of its lines kept.

use super::written::{
    after_components, charset_of, components, keep_written, kind, params_of, quoted_printable, quoted_printable_line, reread_head, split_line,
};
use super::*;

/// The longest input read: as much as an address book file opened is (one written with its cards'
/// files, as a `.pst` import keeps them, reads back whole).
pub(super) const MAX_INPUT: usize = 16 << 20;

/// The values of a list property (`CATEGORIES:Work,Clients\, old`): parted at each comma not
/// escaped.
pub(super) fn list_values(v: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut it = v.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                if let Some(o) = it.next() {
                    out.last_mut().into_iter().for_each(|s| s.push(if matches!(o, 'n' | 'N') { ' ' } else { o }));
                }
            }
            ',' => out.push(String::new()),
            c => out.last_mut().into_iter().for_each(|s| s.push(c)),
        }
        // A stranger's list of a million commas isn't kept whole.
        if out.len() > 4 * MAX_CARD_CATEGORIES {
            break;
        }
    }
    out
}

/// A `PHOTO` property's value and parameters, when it carries the picture itself (a link to one
/// isn't fetched: Quatrelle never loads remote content on its own).
fn photo_of(value: &str, params: &[(String, String)]) -> Option<Photo> {
    let value = value.trim();
    let (media, b64) = match value.strip_prefix("data:") {
        // vCard 4: `data:image/jpeg;base64,…`
        Some(rest) => {
            let (head, data) = rest.split_once(',')?;
            if !head.to_ascii_lowercase().contains("base64") {
                return None;
            }
            (head.split(';').next().unwrap_or("").to_string(), data.to_string())
        }
        None => {
            let encoding = params.iter().find(|(k, _)| k == "ENCODING").map(|(_, v)| v.to_ascii_lowercase()).unwrap_or_default();
            if !encoding.contains('b') && !encoding.contains("base64") {
                return None;
            }
            let kind = params.iter().find(|(k, _)| k == "TYPE").map(|(_, v)| v.to_ascii_lowercase()).unwrap_or_default();
            let media = match kind.trim_matches('"') {
                "png" => "image/png",
                "gif" => "image/gif",
                "webp" => "image/webp",
                _ => "image/jpeg",
            };
            (media.to_string(), value.to_string())
        }
    };
    let bytes = base64_decode(&b64)?;
    if bytes.is_empty() || bytes.len() > MAX_PHOTO {
        return None;
    }
    Some(Photo { media: if media.is_empty() { "image/jpeg".into() } else { media }, base64: base64_encode(&bytes) })
}

/// Read every card in a text (one `.vcf` can hold many).
pub fn parse(text: &str) -> Vec<Card> {
    // At a character's start (a cut inside one would read the whole text).
    let mut end = MAX_INPUT.min(text.len());
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let text = text.get(..end).unwrap_or_default();
    let mut unfolded: Vec<String> = Vec::new();
    // Whether the last line's head says quoted-printable, and whether that head is still open
    // (no colon yet, and short enough to be one): kept beside the line, so a line growing by
    // continuations isn't rescanned at each one (1 MiB of `=` lines took seconds).
    let (mut qp, mut head_open) = (false, false);
    for l in text.split('\n') {
        let l = l.strip_suffix('\r').unwrap_or(l);
        match (l.strip_prefix(' ').or_else(|| l.strip_prefix('\t')), unfolded.last_mut()) {
            // 2.1's quoted-printable values break lines with a trailing `=`, the next line as it is.
            (_, Some(prev)) if prev.ends_with('=') && qp => {
                prev.pop();
                prev.push_str(l);
                (qp, head_open) = reread_head(prev, qp, head_open);
            }
            (Some(rest), Some(prev)) => {
                prev.push_str(rest);
                (qp, head_open) = reread_head(prev, qp, head_open);
            }
            _ => {
                (qp, head_open) = reread_head(l, false, true);
                unfolded.push(l.to_string());
            }
        }
    }
    let mut cards = Vec::new();
    let mut cur: Option<Card> = None;
    for raw in unfolded {
        let Some((head, value)) = split_line(&raw) else { continue };
        let decoded;
        let value = if quoted_printable_line(head) {
            decoded = quoted_printable(value, charset_of(head));
            decoded.as_str()
        } else {
            value
        };
        // Properties may carry a group prefix (`item1.EMAIL`).
        let name = head.split(';').next().unwrap_or("").rsplit('.').next().unwrap_or("").trim().to_ascii_uppercase();
        let params = params_of(head);
        match name.as_str() {
            "BEGIN" if value.trim().eq_ignore_ascii_case("VCARD") => cur = Some(Card::default()),
            "END" if value.trim().eq_ignore_ascii_case("VCARD") => {
                if let Some(c) = cur.take()
                    && cards.len() < 50_000
                {
                    cards.push(c);
                }
            }
            _ => {
                let Some(c) = cur.as_mut() else { continue };
                let text = || components(value).join(" ").trim().to_string();
                match name.as_str() {
                    "VERSION" | "PRODID" | "REV" => {}
                    "UID" => c.uid = crate::ical::stored_uid(value),
                    "FN" => c.name = text(),
                    "N" => {
                        let n = components(value);
                        c.family = n.first().cloned().unwrap_or_default();
                        c.given = n.get(1).cloned().unwrap_or_default();
                        let rest = after_components(value, 2).unwrap_or("");
                        c.name_rest = if rest.len() > MAX_NAME_REST || rest.chars().all(|ch| ch == ';') { String::new() } else { rest.to_string() };
                    }
                    "EMAIL" if c.emails.len() < MAX_CARD_EMAILS => {
                        let t = Typed { value: value.trim().to_string(), kind: kind(&params) };
                        keep_written(c, "EMAIL", &t.value, &raw, &params);
                        c.emails.push(t);
                    }
                    "TEL" if c.phones.len() < MAX_CARD_PHONES => {
                        let v = value.trim();
                        let t = Typed { value: v.strip_prefix("tel:").unwrap_or(v).to_string(), kind: kind(&params) };
                        keep_written(c, "TEL", &t.value, &raw, &params);
                        c.phones.push(t);
                    }
                    "ORG" => {
                        let parts: Vec<String> = components(value).into_iter().filter(|x| !x.is_empty()).collect();
                        c.org = parts.first().map(|x| x.trim().to_string()).unwrap_or_default();
                        c.department = parts.get(1).map(|x| x.trim().to_string()).unwrap_or_default();
                    }
                    "TITLE" => c.title = text(),
                    "ROLE" => c.profession = text(),
                    "URL" => {
                        if c.web.is_empty() {
                            c.web = value.trim().to_string();
                        }
                    }
                    "IMPP" => {
                        let v = value.trim();
                        if c.im.is_empty() {
                            c.im = v.strip_prefix("xmpp:").unwrap_or(v).to_string();
                        }
                    }
                    "NICKNAME" => c.nickname = components(value).join(", "),
                    "ANNIVERSARY" => c.anniversary = birthday_of(value).unwrap_or_default(),
                    "X-OFFICE" => c.office = text(),
                    "X-MANAGER" => c.manager = text(),
                    "X-ASSISTANT" => c.assistant = text(),
                    "X-SPOUSE" => c.spouse = text(),
                    "PHOTO" => {
                        if c.photo.is_none() {
                            c.photo = photo_of(value, &params);
                        }
                    }
                    "NOTE" => c.note = components(value).join(";"),
                    "ADR" if c.addresses.len() < MAX_CARD_ADDRESSES => {
                        let a = components(value);
                        let part = |i: usize| a.get(i).map(|x| x.trim().to_string()).unwrap_or_default();
                        let street = [part(0), part(1), part(2)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
                        let adr = PostalAddress { kind: kind(&params), street, city: part(3), region: part(4), postcode: part(5), country: part(6) };
                        if !adr.is_empty() {
                            c.addresses.push(adr);
                        }
                    }
                    "BDAY" if birthday_of(value).is_some() => c.birthday = birthday_of(value).unwrap_or_default(),
                    "CATEGORIES" => {
                        let all = list_values(value);
                        let names = c.categories.iter().map(String::as_str).chain(all.iter().map(String::as_str));
                        c.categories = card_categories(names);
                    }
                    "CLASS" => c.private = matches!(value.trim().to_ascii_uppercase().as_str(), "PRIVATE" | "CONFIDENTIAL"),
                    _ => {
                        if c.extra.len() < 200 {
                            c.extra.push(raw.clone());
                        }
                    }
                }
            }
        }
    }
    cards
}
