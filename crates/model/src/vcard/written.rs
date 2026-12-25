// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! vCard content lines read one by one: a structured value's components, the kind a line's
//! parameters give, the quoted-printable text of the older versions, what a field reads from its
//! line, and the lines kept as written ([`Card::as_written`]).

use super::{Card, MAX_NAME_REST, PostalAddress};

/// A component of a structured value (`N`, `ORG`): split on unescaped `;`, unescaped.
pub(super) fn components(v: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut it = v.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n' | 'N') => out.last_mut().into_iter().for_each(|s| s.push('\n')),
                Some(o) => out.last_mut().into_iter().for_each(|s| s.push(o)),
                None => {}
            },
            ';' => out.push(String::new()),
            c => out.last_mut().into_iter().for_each(|s| s.push(c)),
        }
    }
    out
}

/// The kind from `TYPE` parameters (`TYPE=work`, `TYPE=WORK,VOICE`, 3.0's bare `WORK`).
pub(super) fn kind(params: &[(String, String)]) -> String {
    let mut kinds: Vec<String> = Vec::new();
    for (k, v) in params {
        if k == "TYPE" {
            // Each value apart from its quotes: some are quoted alone (`"voice,work",PREF`).
            kinds.extend(v.split(',').map(|x| x.trim().trim_matches('"').trim().to_ascii_lowercase()));
        } else if v.is_empty() {
            kinds.push(k.to_ascii_lowercase());
        }
    }
    kinds.retain(|k| !matches!(k.as_str(), "internet" | "voice" | "pref" | "x400"));
    kinds.into_iter().next().unwrap_or_default()
}

/// Whether a property's head (`NOTE;ENCODING=QUOTED-PRINTABLE`, 2.1's bare
/// `NOTE;QUOTED-PRINTABLE`) says its value is quoted-printable.
pub(super) fn quoted_printable_line(line: &str) -> bool {
    let head = line.split(':').next().unwrap_or("");
    head.split(';').skip(1).any(|p| {
        let v = p.split_once('=').map_or(p, |(k, v)| if k.trim().eq_ignore_ascii_case("ENCODING") { v } else { "" });
        v.trim().trim_matches('"').eq_ignore_ascii_case("QUOTED-PRINTABLE")
    })
}

/// The longest property head read: past it a line's head is taken as settled.
const MAX_HEAD: usize = 4096;

/// A line's (quoted-printable, head still open) after it grew: its head is read again only
/// while it has no colon and is short, so each line costs at most [`MAX_HEAD`] bytes.
pub(super) fn reread_head(line: &str, qp: bool, open: bool) -> (bool, bool) {
    if !open {
        return (qp, false);
    }
    let mut end = line.len().min(MAX_HEAD);
    while !line.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let head = line.get(..end).unwrap_or_default();
    (quoted_printable_line(head), !head.contains(':') && line.len() < MAX_HEAD)
}

/// Upper-cased value of `CHARSET=` in a property head; empty means UTF-8.
pub(super) fn charset_of(head: &str) -> String {
    head.split(';')
        .skip(1)
        .find_map(|p| p.split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case("CHARSET")))
        .map(|(_, v)| v.trim().trim_matches('"').to_ascii_uppercase())
        .unwrap_or_default()
}

/// A quoted-printable value as text: `=XX` bytes read in its character set (UTF-8, or the
/// single-byte Western sets older phones and address books wrote).
pub(super) fn quoted_printable(v: &str, charset: String) -> String {
    let mut bytes = Vec::with_capacity(v.len());
    let b = v.as_bytes();
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        let hex = |j: usize| b.get(j).and_then(|h| (*h as char).to_digit(16));
        match (c, hex(i + 1), hex(i + 2)) {
            (b'=', Some(hi), Some(lo)) => {
                bytes.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
                i += 3;
            }
            _ => {
                bytes.push(c);
                i += 1;
            }
        }
    }
    let single_byte = charset.starts_with("ISO-8859")
        || charset.starts_with("WINDOWS-125")
        || charset.starts_with("CP125")
        || charset == "LATIN1"
        || charset == "US-ASCII";
    match String::from_utf8(bytes) {
        Ok(s) if !single_byte => s,
        Ok(s) if s.is_ascii() => s,
        Ok(s) => s.bytes().map(western).collect(),
        Err(e) => e.into_bytes().into_iter().map(western).collect(),
    }
}

/// A byte of Windows-1252 (a superset of Latin-1 for text) as a character.
pub(super) fn western(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—',
        '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH.get(usize::from(b - 0x80)).copied().unwrap_or('?'),
        _ => char::from(b),
    }
}

/// Where a structured value's components are parted: its unescaped `;`s.
pub(super) fn separators(v: &str) -> Vec<usize> {
    let mut at = Vec::new();
    let mut escaped = false;
    for (i, c) in v.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            ';' => at.push(i),
            _ => {}
        }
    }
    at
}

/// What follows the first `n` components of a structured value, as written (`None` when it has
/// no more).
pub(super) fn after_components(v: &str, n: usize) -> Option<&str> {
    let i = *separators(v).get(n.checked_sub(1)?)?;
    v.get(i + 1..)
}

/// A content line's head and value, split at its first colon outside quotes.
pub(super) fn split_line(raw: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    let colon = raw.char_indices().find(|(_, c)| {
        if *c == '"' {
            quoted = !quoted;
        }
        *c == ':' && !quoted
    })?;
    Some((raw.get(..colon.0).unwrap_or(""), raw.get(colon.0 + 1..).unwrap_or("")))
}

/// A head's parameters, keys upper-cased (a bare one, 3.0's `WORK`, with an empty value). A `;`
/// between quotes is the value's own.
pub(super) fn params_of(head: &str) -> Vec<(String, String)> {
    let mut quoted = false;
    let ends = move |c: char| {
        if c == '"' {
            quoted = !quoted;
        }
        c == ';' && !quoted
    };
    head.split(ends)
        .skip(1)
        .map(|p| p.split_once('=').map_or((p.trim().to_ascii_uppercase(), String::new()), |(k, v)| (k.trim().to_ascii_uppercase(), v.to_string())))
        .collect()
}

/// A line of a vCard 2.1 as 3.0 has it: its value `value` as decoded, on one line, and its bare
/// types (`WORK;PREF`) named; no character set, no encoding but base64's. `None`: it's the same.
pub(super) fn later_line(head: &str, value: &str, params: &[(String, String)]) -> Option<String> {
    let plain = |(k, v): &(String, String)| !v.is_empty() && !matches!(k.as_str(), "CHARSET" | "ENCODING");
    if params.iter().all(plain) && !value.contains(['\r', '\n']) {
        return None;
    }
    let encoding = |word: &str| matches!(word, "QUOTED-PRINTABLE" | "BASE64" | "B" | "7BIT" | "8BIT");
    let is_base64 = |word: &str| matches!(word.trim().to_ascii_uppercase().as_str(), "BASE64" | "B");
    let (mut types, mut rest, mut base64) = (Vec::new(), String::new(), false);
    for (k, v) in params {
        match k.as_str() {
            "CHARSET" => {}
            "ENCODING" => base64 |= is_base64(v),
            _ if v.is_empty() && encoding(k) => base64 |= is_base64(k),
            _ if v.is_empty() => types.push(k.as_str()),
            "TYPE" => types.push(v.as_str()),
            _ => rest.push_str(&format!(";{k}={v}")),
        }
    }
    let name = head.split(';').next().unwrap_or_default();
    let types = if types.is_empty() { String::new() } else { format!(";TYPE={}", types.join(",")) };
    let value = value.replace("\r\n", "\n").replace(['\r', '\n'], "\\n");
    Some(format!("{name}{types}{rest}{}:{value}", if base64 { ";ENCODING=b" } else { "" }))
}

/// Where an address's or number's line as written is kept ([`Card::as_written`]).
pub(super) fn written_key(prop: &str, value: &str) -> String {
    format!("{prop}:{value}")
}

/// Where the `nth` line of one value is kept, counted from 0: of two with one value (a number
/// both work and home, with a preference each), each its own.
pub(super) fn nth_key(key: &str, nth: usize) -> String {
    if nth == 0 { key.to_string() } else { format!("{key}\u{1f}{nth}") }
}

/// Where a postal address's line as written is kept: by what it says, its kind aside.
pub(super) fn address_key(a: &PostalAddress) -> String {
    written_key("ADR", &[&a.street, &a.city, &a.region, &a.postcode, &a.country].map(|x| x.as_str()).join("\u{1f}"))
}

/// The longest line kept as written: a longer one (hostile, or a mistake) is written back the
/// plain way, so a card can't grow the cache by what its lines carry.
const MAX_WRITTEN: usize = 2048;

/// Whether a line can go back into the card written as it is: not 2.1's quoted-printable or
/// character set, nor 3.0's bare `WORK`; 3.0's base64 (`ENCODING=b`) only in a 3.0 card, which
/// goes back as 3.0.
fn fits(version: &str, raw: &str, params: &[(String, String)]) -> bool {
    let base64 = |v: &str| version == "3.0" && v.trim().trim_matches('"').eq_ignore_ascii_case("b");
    raw.len() <= MAX_WRITTEN && params.iter().all(|(k, v)| !v.is_empty() && k != "CHARSET" && (k != "ENCODING" || base64(v)))
}

/// Keep a line as written under `key`, when it [`fits`].
pub(super) fn keep_written(c: &mut Card, key: &str, raw: &str, params: &[(String, String)]) {
    if fits(&c.version, raw, params) {
        c.as_written.insert(key.to_string(), raw.to_string());
    }
}

/// A line's property name, without its group, upper-cased.
pub(super) fn prop_of(head: &str) -> String {
    head.split(';').next().unwrap_or("").rsplit('.').next().unwrap_or("").trim().to_ascii_uppercase()
}

/// `N`'s family and given names, and the rest as written (additional names; prefixes;
/// suffixes), empty when there's none or it's too long to keep.
pub(super) fn name_of(value: &str) -> (String, String, String) {
    let n = components(value);
    let rest = after_components(value, 2).unwrap_or("");
    let rest = if rest.len() > MAX_NAME_REST || rest.chars().all(|ch| ch == ';') { String::new() } else { rest.to_string() };
    (n.first().cloned().unwrap_or_default(), n.get(1).cloned().unwrap_or_default(), rest)
}

/// `ORG`'s company, and the units after it, one after another (`Story, Animation`).
pub(super) fn org_of(value: &str) -> (String, String) {
    let parts = components(value);
    let company = parts.first().map(|x| x.trim().to_string()).unwrap_or_default();
    (company, parts.iter().skip(1).map(|x| x.trim()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "))
}

/// A text value (`FN`, `TITLE`): its parts, should it have any, one after another.
pub(super) fn text_of(value: &str) -> String {
    components(value).join(" ").trim().to_string()
}

/// A note: as written, but for its escapes.
pub(super) fn note_of(value: &str) -> String {
    components(value).join(";")
}

/// A nickname, its names one after another as written.
pub(super) fn nickname_of(value: &str) -> String {
    components(value).join(", ")
}

/// A link (`URL`, `IMPP`): as written, but for the escapes some write in one (`http\\://`).
pub(super) fn uri_of(value: &str) -> String {
    components(value).join(";").trim().replace(['\r', '\n'], "")
}

/// An instant-messaging address, without the `xmpp:` most are written with.
pub(super) fn im_of(value: &str) -> String {
    let v = uri_of(value);
    v.strip_prefix("xmpp:").map_or_else(|| v.clone(), |x| x.trim().to_string())
}

/// Whether a `CLASS` says the card is private.
pub(super) fn private_of(value: &str) -> bool {
    matches!(value.trim().to_ascii_uppercase().as_str(), "PRIVATE" | "CONFIDENTIAL")
}

/// A postal address from `ADR`, its kind aside: the box, the extended address and the street
/// as the street's lines.
pub(super) fn address_of(value: &str) -> PostalAddress {
    let a = components(value);
    let part = |i: usize| a.get(i).map(|x| x.trim().to_string()).unwrap_or_default();
    let street = [part(0), part(1), part(2)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
    PostalAddress { kind: String::new(), street, city: part(3), region: part(4), postcode: part(5), country: part(6) }
}

/// An address's or number's line as it goes back: as written while it's of the kind read from
/// it, else with its group and other parameters and the new kind as its type. `None` when it
/// isn't a line of `prop` (a cache edited by hand can't make a card write another property).
pub(super) fn written_again(line: &str, prop: &str, kind_now: &str) -> Option<String> {
    let (head, value) = split_line(line)?;
    let name = head.split(';').next().unwrap_or("").rsplit('.').next().unwrap_or("").trim();
    if !name.eq_ignore_ascii_case(prop) {
        return None;
    }
    if kind(&params_of(head)) == kind_now {
        return Some(line.replace(['\r', '\n'], ""));
    }
    let mut parts = head.split(';');
    let mut out = parts.next().unwrap_or("").to_string();
    for p in parts.filter(|p| p.split_once('=').is_some_and(|(k, _)| !k.trim().eq_ignore_ascii_case("TYPE"))) {
        out.push(';');
        out.push_str(p);
    }
    if !kind_now.is_empty() {
        out.push_str(";TYPE=");
        out.push_str(kind_now);
    }
    Some(format!("{out}:{value}").replace(['\r', '\n'], ""))
}

#[cfg(test)]
mod tests {
    use super::super::*;

    /// A card from a server written back as it was read: all of its name (a middle name, a
    /// prefix and a suffix were dropped), and its addresses' and numbers' lines whole, with their
    /// group (an Apple label beside one was left naming nothing), every type and their preference.
    /// One whose kind was changed is written with the new kind, its group and preference kept.
    #[test]
    fn a_server_card_is_written_back_whole() {
        let card = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:zoe\r\nFN:Dr. Zoe Marie Park Jr.\r\nN:Park;Zoe;Marie;Dr.;Jr.\r\n\
item1.TEL;TYPE=WORK,FAX;PREF=1:+1 555 0100\r\nitem1.X-ABLabel:Studio fax\r\n\
EMAIL;TYPE=INTERNET,WORK;PREF=1:zoe@studio.example\r\nTEL;VALUE=uri;TYPE=cell:tel:+49-151-234\r\nEND:VCARD\r\n";
        let c = parse(card).remove(0);
        assert_eq!((c.given.as_str(), c.family.as_str()), ("Zoe", "Park"));
        assert_eq!(c.phones[1], Typed { value: "+49-151-234".into(), kind: "cell".into() });
        let out = write(&c);
        for line in [
            "N:Park;Zoe;Marie;Dr.;Jr.",
            "item1.TEL;TYPE=WORK,FAX;PREF=1:+1 555 0100",
            "item1.X-ABLabel:Studio fax",
            "EMAIL;TYPE=INTERNET,WORK;PREF=1:zoe@studio.example",
            "TEL;VALUE=uri;TYPE=cell:tel:+49-151-234",
        ] {
            assert!(out.lines().any(|l| l == line), "{line}:\n{out}");
        }
        let mut changed = c.clone();
        changed.phones[0].kind = "home".into();
        changed.given = "Zoë".into();
        let out = write(&changed);
        assert!(out.lines().any(|l| l == "item1.TEL;PREF=1;TYPE=home:+1 555 0100"), "{out}");
        assert!(out.lines().any(|l| l == "N:Park;Zoë;Marie;Dr.;Jr."), "{out}");
        // A card made here is written as before.
        let mine = Card { name: "Ann Lee".into(), given: "Ann".into(), family: "Lee".into(), ..Default::default() };
        assert!(write(&mine).lines().any(|l| l == "N:Lee;Ann;;;"));
    }

    /// The name's other parts read as text for the servers that keep them in fields of their
    /// own, and are set from those fields back into the card's `N`; a hostile rest is bounded.
    #[test]
    fn the_names_other_parts_read_and_set() {
        let c = parse("BEGIN:VCARD\nFN:Dr. Zoe Park\nN:Park;Zoe;Marie\\, Ann;Dr.;Jr.\nEND:VCARD\n").remove(0);
        assert_eq!(c.name_extras(), ["Marie, Ann".to_string(), "Dr.".to_string(), "Jr.".to_string()]);
        let mut d = Card { name: "Zoe Park".into(), ..Default::default() };
        d.set_name_extras("Marie, Ann", "Dr.", "Jr.");
        assert_eq!(d.name_rest, "Marie\\, Ann;Dr.;Jr.");
        assert_eq!(d.name_extras(), c.name_extras());
        d.set_name_extras(" ", "", "");
        assert_eq!(d.name_rest, "", "nothing to keep");
        d.set_name_extras("", "", "Jr.");
        assert!(write(&d).lines().any(|l| l == "N:;;;;Jr."), "{}", write(&d));
        let long = format!("BEGIN:VCARD\nFN:A\nN:A;B;{}\nEND:VCARD\n", "x".repeat(5000));
        assert_eq!(parse(&long)[0].name_rest, "", "too long to keep");
        d.set_name_extras(&"y".repeat(5000), "", "");
        assert!(d.name_rest.len() < 1100);
    }
}
