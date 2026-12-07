// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Writing cards: a [`Card`] as vCard text, its lines as they were read where they still say the same.

use super::reading::{list_values, photo_of};
use super::written::{
    address_key, after_components, name_of, nickname_of, note_of, nth_key, org_of, params_of, private_of, prop_of, separators, split_line, text_of,
    written_again, written_key,
};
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

/// A field's line kept as written under `key` ([`Card::as_written`]), with its head and value:
/// one of that property only (`ANNIVERSARY`'s may be 3.0's `X-ANNIVERSARY`), so a cache edited
/// by hand can't make a card write another.
fn kept<'a>(c: &'a Card, key: &str) -> Option<(&'a String, &'a str, &'a str)> {
    let line = c.as_written.get(key)?;
    let (head, value) = split_line(line)?;
    let prop = prop_of(head);
    let base = key.split('\u{1f}').next().unwrap_or(key);
    (prop == base || (base == "ANNIVERSARY" && prop == "X-ANNIVERSARY")).then_some((line, head, value))
}

/// A head without `SORT-AS`, which sorted the old value.
fn unsorted(head: &str) -> String {
    head.split(';').filter(|p| !p.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("SORT-AS"))).collect::<Vec<_>>().join(";")
}

/// A field's line: as it was read while it still says what the card does (`same` reads its
/// value), else what it says now (`value`, as written) with its group and parameters; `fresh`
/// the head of one the card didn't have.
fn one_line(c: &Card, key: &str, fresh: &str, value: &str, same: impl Fn(&str) -> bool) -> String {
    let line = match kept(c, key) {
        Some((line, _, was)) if same(was) => line.clone(),
        Some((_, head, _)) => format!("{}:{value}", unsorted(head)),
        None => format!("{fresh}:{value}"),
    };
    line.replace(['\r', '\n'], "")
}

/// A day as vCard writes one (`19850412`, `--0412`).
fn date_value(day: &str) -> String {
    match day.strip_prefix("--") {
        Some(md) => format!("--{}", md.replace('-', "")),
        None => day.replace('-', ""),
    }
}

/// A picture as a 3.0 card (`ENCODING=b`) or a 4.0 one (a `data:` URI) holds it.
fn photo_line(ph: &Photo, three: bool) -> String {
    let media: String = ph.media.chars().filter(|ch| ch.is_ascii_alphanumeric() || "/+.-".contains(*ch)).collect();
    let media = if media.is_empty() { "image/jpeg".to_string() } else { media };
    if three {
        let kind = media.strip_prefix("image/").unwrap_or("jpeg").to_ascii_uppercase();
        format!("PHOTO;ENCODING=b;TYPE={kind}:{}", ph.base64)
    } else {
        // The comma escaped, as every 4.0 value's (RFC 6350 erratum 3845): unescaped, a server
        // reading the value as a list (Radicale's vobject) keeps only `data:image/…`.
        format!("PHOTO:data:{media};base64\\,{}", ph.base64)
    }
}

/// A card as vCard text: 3.0 for one read so, else 4.0.
pub fn write(c: &Card) -> String {
    let three = c.version == "3.0";
    let version = if three { "VERSION:3.0" } else { "VERSION:4.0" };
    let mut lines: Vec<String> = vec!["BEGIN:VCARD".into(), version.into(), "PRODID:-//Quatrelle//Quatrelle//EN".into()];
    lines.push(format!("UID:{}", c.uid.replace(['\r', '\n'], "")));
    let shown = c.display();
    lines.push(one_line(c, "FN", "FN", &esc(&shown), |v| text_of(v) == shown));
    // Five components: the rest as written, made up to three.
    let rest = c.name_rest.replace(['\r', '\n'], "");
    let pad = ";".repeat(2usize.saturating_sub(separators(&rest).len()));
    let n = format!("{};{};{rest}{pad}", esc(&c.family), esc(&c.given));
    lines.push(one_line(c, "N", "N", &n, |v| name_of(v) == (c.family.clone(), c.given.clone(), c.name_rest.clone())));
    // The `i`th of a list, the line kept for the same `nth` of its value.
    let typed = |prop: &str, list: &[Typed], i: usize, t: &Typed| {
        let kind = t.kind.replace(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-', "");
        let nth = list.get(..i).unwrap_or_default().iter().filter(|x| x.value == t.value).count();
        // A link's backslash escaped, as it's read ([`written::uri_of`]).
        let value = t.value.replace(['\r', '\n'], "");
        let value = if matches!(prop, "URL" | "IMPP") { value.replace('\\', "\\\\") } else { value };
        if let Some(line) = c.as_written.get(&nth_key(&written_key(prop, &t.value), nth)).and_then(|l| written_again(l, prop, &kind)) {
            line
        } else if kind.is_empty() {
            format!("{prop}:{value}")
        } else {
            format!("{prop};TYPE={kind}:{value}")
        }
    };
    lines.extend(c.emails.iter().enumerate().map(|(i, e)| typed("EMAIL", &c.emails, i, e)));
    lines.extend(c.phones.iter().enumerate().map(|(i, p)| typed("TEL", &c.phones, i, p)));
    let links = |list: &[Typed]| list.iter().filter(|t| !t.value.trim().is_empty()).cloned().collect::<Vec<_>>();
    let (pages, ims) = (links(&c.web_pages), links(&c.ims));
    lines.extend(pages.iter().enumerate().map(|(i, t)| typed("URL", &pages, i, t)));
    lines.extend(ims.iter().enumerate().map(|(i, t)| typed("IMPP", &ims, i, t)));
    if !c.org.is_empty() || !c.department.is_empty() {
        // The units as written while the department is what was read from them (two, say).
        let was = kept(c, "ORG").map(|(_, _, v)| v).filter(|v| org_of(v).1 == c.department);
        let units = match was {
            Some(v) => after_components(v, 1).unwrap_or_default().replace(['\r', '\n'], ""),
            None => esc(&c.department),
        };
        let value = if units.is_empty() { esc(&c.org) } else { format!("{};{units}", esc(&c.org)) };
        lines.push(one_line(c, "ORG", "ORG", &value, |v| org_of(v) == (c.org.clone(), c.department.clone())));
    }
    for (prop, field) in
        [("TITLE", &c.title), ("ROLE", &c.profession), ("X-OFFICE", &c.office), ("X-MANAGER", &c.manager), ("X-ASSISTANT", &c.assistant)]
    {
        if !field.is_empty() {
            lines.push(one_line(c, prop, prop, &esc(field), |v| text_of(v) == *field));
        }
    }
    if !c.nickname.is_empty() {
        lines.push(one_line(c, "NICKNAME", "NICKNAME", &esc(&c.nickname), |v| nickname_of(v) == c.nickname));
    }
    if !c.spouse.is_empty() {
        lines.push(one_line(c, "X-SPOUSE", "X-SPOUSE", &esc(&c.spouse), |v| text_of(v) == c.spouse));
    }
    if let Some(a) = birthday_of(&c.anniversary) {
        // 3.0 has no `ANNIVERSARY`: a new one goes as the `X-ANNIVERSARY` its clients read.
        let fresh = if three { "X-ANNIVERSARY" } else { "ANNIVERSARY" };
        lines.push(one_line(c, "ANNIVERSARY", fresh, &date_value(&a), |v| birthday_of(v).as_deref() == Some(a.as_str())));
    }
    if let Some(ph) = &c.photo {
        // As written while it's the same picture.
        let was = kept(c, "PHOTO").filter(|(_, head, v)| photo_of(v, &params_of(head)).as_ref() == Some(ph));
        lines.push(match was {
            Some((line, _, _)) => line.replace(['\r', '\n'], ""),
            None => photo_line(ph, three),
        });
    }
    if !c.note.is_empty() {
        lines.push(one_line(c, "NOTE", "NOTE", &esc(&c.note), |v| note_of(v) == c.note));
    }
    for (i, a) in c.addresses.iter().enumerate().filter(|(_, a)| !a.is_empty()) {
        let kind = a.kind.replace(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-', "");
        // As written while it says the same (its box and the rest of its street apart, its
        // label and its place on the map), with its new kind as its type.
        let nth = c.addresses.get(..i).unwrap_or_default().iter().filter(|b| address_key(b) == address_key(a)).count();
        if let Some(line) = c.as_written.get(&nth_key(&address_key(a), nth)).and_then(|l| written_again(l, "ADR", &kind)) {
            lines.push(line);
            continue;
        }
        let head = if kind.is_empty() { "ADR".to_string() } else { format!("ADR;TYPE={kind}") };
        lines.push(format!("{head}:;;{};{};{};{};{}", esc(&a.street), esc(&a.city), esc(&a.region), esc(&a.postcode), esc(&a.country)));
    }
    if let Some(b) = birthday_of(&c.birthday) {
        lines.push(one_line(c, "BDAY", "BDAY", &date_value(&b), |v| birthday_of(v).as_deref() == Some(b.as_str())));
    }
    lines.extend(category_lines(c));
    // Private, as read (`CLASS:PUBLIC` too) while it still says so.
    match kept(c, "CLASS") {
        Some((line, _, v)) if private_of(v) == c.private => lines.push(line.replace(['\r', '\n'], "")),
        _ if c.private => lines.push(one_line(c, "CLASS", "CLASS", "PRIVATE", |_| false)),
        _ => {}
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

/// The categories' lines: those read, as written, while the categories are what they gave; else
/// one line (the first one's head, should there have been one) with them all.
fn category_lines(c: &Card) -> Vec<String> {
    let now = card_categories(c.categories.iter().map(String::as_str));
    let lines: Vec<(&String, &str, &str)> = (0..MAX_CARD_CATEGORIES).filter_map(|i| kept(c, &nth_key("CATEGORIES", i))).collect();
    let values: Vec<String> = lines.iter().flat_map(|(_, _, v)| list_values(v)).collect();
    if !lines.is_empty() && card_categories(values.iter().map(String::as_str)) == now {
        return lines.iter().map(|(l, _, _)| l.replace(['\r', '\n'], "")).collect();
    }
    if now.is_empty() {
        return Vec::new();
    }
    let head = lines.first().map_or_else(|| "CATEGORIES".to_string(), |(_, head, _)| unsorted(head));
    vec![format!("{head}:{}", now.iter().map(|x| esc(x)).collect::<Vec<_>>().join(","))]
}
