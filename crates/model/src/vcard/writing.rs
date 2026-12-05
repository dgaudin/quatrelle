// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Writing cards: a [`Card`] as vCard text, its lines as they were read where they still say the same.

use super::written::{separators, split_line, written_again, written_key};
use super::*;

pub(super) fn esc(v: &str) -> String {
    v.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace(['\n', '\r'], "\\n")
}

/// Fold a content line at 75 octets, on character boundaries; a character it may not hold
/// ([`crate::ical::allowed`]) is left out.
fn fold(line: &str, out: &mut String) {
    let mut width = 0;
    for c in line.chars().filter(|c| crate::ical::allowed(*c)) {
        let n = c.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += n;
    }
    out.push_str("\r\n");
}

/// Whether a line is read as a card's `BEGIN` or `END`.
fn begins_or_ends_a_card(line: &str) -> bool {
    // Cut where the reader cuts (the first colon outside quotes), not at the first colon.
    let Some((head, value)) = split_line(line) else { return false };
    let name = head.split(';').next().unwrap_or("").rsplit('.').next().unwrap_or("").trim();
    (name.eq_ignore_ascii_case("BEGIN") || name.eq_ignore_ascii_case("END")) && value.trim().eq_ignore_ascii_case("VCARD")
}

/// A card as vCard 4.0 text.
pub fn write(c: &Card) -> String {
    let mut lines: Vec<String> = vec!["BEGIN:VCARD".into(), "VERSION:4.0".into(), "PRODID:-//Quatrelle//Quatrelle//EN".into()];
    lines.push(format!("UID:{}", c.uid.replace(['\r', '\n'], "")));
    lines.push(format!("FN:{}", esc(&c.display())));
    // Five components: the rest as written, made up to three.
    let rest = c.name_rest.replace(['\r', '\n'], "");
    let pad = ";".repeat(2usize.saturating_sub(separators(&rest).len()));
    lines.push(format!("N:{};{};{rest}{pad}", esc(&c.family), esc(&c.given)));
    let typed = |prop: &str, t: &Typed| {
        let kind = t.kind.replace(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-', "");
        if let Some(line) = c.as_written.get(&written_key(prop, &t.value)).and_then(|l| written_again(l, prop, &kind)) {
            line
        } else if kind.is_empty() {
            format!("{prop}:{}", t.value.replace(['\r', '\n'], ""))
        } else {
            format!("{prop};TYPE={kind}:{}", t.value.replace(['\r', '\n'], ""))
        }
    };
    lines.extend(c.emails.iter().map(|e| typed("EMAIL", e)));
    lines.extend(c.phones.iter().map(|p| typed("TEL", p)));
    if !c.org.is_empty() || !c.department.is_empty() {
        lines.push(format!("ORG:{};{}", esc(&c.org), esc(&c.department)));
    }
    if !c.title.is_empty() {
        lines.push(format!("TITLE:{}", esc(&c.title)));
    }
    if !c.profession.is_empty() {
        lines.push(format!("ROLE:{}", esc(&c.profession)));
    }
    if !c.office.is_empty() {
        lines.push(format!("X-OFFICE:{}", esc(&c.office)));
    }
    if !c.manager.is_empty() {
        lines.push(format!("X-MANAGER:{}", esc(&c.manager)));
    }
    if !c.assistant.is_empty() {
        lines.push(format!("X-ASSISTANT:{}", esc(&c.assistant)));
    }
    if !c.web.is_empty() {
        lines.push(format!("URL:{}", c.web.replace(['\r', '\n'], "")));
    }
    if !c.im.is_empty() {
        lines.push(format!("IMPP:{}", c.im.replace(['\r', '\n'], "")));
    }
    if !c.nickname.is_empty() {
        lines.push(format!("NICKNAME:{}", esc(&c.nickname)));
    }
    if !c.spouse.is_empty() {
        lines.push(format!("X-SPOUSE:{}", esc(&c.spouse)));
    }
    if !c.anniversary.is_empty()
        && let Some(a) = birthday_of(&c.anniversary)
    {
        lines.push(match a.strip_prefix("--") {
            Some(md) => format!("ANNIVERSARY:--{}", md.replace('-', "")),
            None => format!("ANNIVERSARY:{}", a.replace('-', "")),
        });
    }
    if let Some(ph) = &c.photo {
        let media = if ph.media.is_empty() { "image/jpeg" } else { ph.media.as_str() };
        lines.push(format!("PHOTO:data:{media};base64,{}", ph.base64));
    }
    if !c.note.is_empty() {
        lines.push(format!("NOTE:{}", esc(&c.note)));
    }
    for a in c.addresses.iter().filter(|a| !a.is_empty()) {
        let kind = a.kind.replace(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-', "");
        let head = if kind.is_empty() { "ADR".to_string() } else { format!("ADR;TYPE={kind}") };
        lines.push(format!("{head}:;;{};{};{};{};{}", esc(&a.street), esc(&a.city), esc(&a.region), esc(&a.postcode), esc(&a.country)));
    }
    if let Some(b) = birthday_of(&c.birthday) {
        lines.push(match b.strip_prefix("--") {
            Some(md) => format!("BDAY:--{}", md.replace('-', "")),
            None => format!("BDAY:{}", b.replace('-', "")),
        });
    }
    let categories = card_categories(c.categories.iter().map(String::as_str));
    if !categories.is_empty() {
        lines.push(format!("CATEGORIES:{}", categories.iter().map(|x| esc(x)).collect::<Vec<_>>().join(",")));
    }
    if c.private {
        lines.push("CLASS:PRIVATE".into());
    }
    // Without the characters a line can't hold (line breaks too), as they'll be written; one
    // that would then begin or end a card when read back (`END:VCARD` and a control
    // character, kept as no end) is left out.
    let line = |x: &String| x.chars().filter(|ch| crate::ical::allowed(*ch)).collect::<String>();
    lines.extend(c.extra.iter().map(line).filter(|x| !begins_or_ends_a_card(x)));
    lines.push("END:VCARD".into());
    let mut out = String::new();
    for l in lines {
        fold(&l, &mut out);
    }
    out
}
