// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! vCard (RFC 6350; 3.0 files read too): the people in an address book.
//!
//! The fields Quatrelle shows and edits are read into a [`Card`]; every other property is kept
//! as written so editing a card from a server loses nothing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub mod csv;
mod groups;
pub mod merge;
mod reading;
mod writing;
mod written;

pub use groups::{GroupMember, MAX_GROUP_MEMBERS, MAX_MEMBER_BYTES, bare_uid, member_changes, member_name, plain_address, same_uid};
pub use reading::{parse, photo_line, read_each};
use writing::esc;
pub use writing::write;
use written::{address_key, after_components, components, nth_key, separators, written_key};

/// A typed value (an address or number with its kind: `work`, `home`, `cell`…).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Typed {
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

/// A list of typed values, or one value alone as a cache written before there were lists keeps
/// it (`"web": "https://…"`).
fn one_or_more<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Typed>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMore {
        One(String),
        More(Vec<Typed>),
    }
    Ok(match OneOrMore::deserialize(d)? {
        OneOrMore::One(v) if v.trim().is_empty() => Vec::new(),
        OneOrMore::One(value) => vec![Typed { value, kind: String::new() }],
        OneOrMore::More(list) => list,
    })
}

/// A postal address with its kind (`work`, `home`, or empty for another), as vCard's `ADR`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostalAddress {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Street and number (lines kept with `\n`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub street: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub city: String,
    /// State or province.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub postcode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub country: String,
}

impl PostalAddress {
    pub fn is_empty(&self) -> bool {
        [&self.street, &self.city, &self.region, &self.postcode, &self.country].iter().all(|x| x.trim().is_empty())
    }

    /// On one line: street, postcode and city, region, country.
    pub fn one_line(&self) -> String {
        let town = format!("{} {}", self.postcode.trim(), self.city.trim()).trim().to_string();
        [self.street.replace('\n', ", ").trim().to_string(), town, self.region.trim().to_string(), self.country.trim().to_string()]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The placeholder year Exchange stores for a birthday entered as day and month only.
const NO_YEAR: &str = "1604";

/// A birthday as written (`YYYY-MM-DD`, or `--MM-DD` without the year), from vCard's `BDAY`
/// (`19900401`, `1990-04-01`, `--0401`, a date and time) or from Exchange, whose placeholder
/// year means "no year": `None` when it isn't a date.
pub fn birthday_of(v: &str) -> Option<String> {
    let v = v.trim();
    let v = v.split('T').next().unwrap_or(v);
    let digits: String = v.chars().filter(char::is_ascii_digit).collect();
    let (year, rest) = if v.starts_with("--") { (None, digits.as_str()) } else { (Some(digits.get(..4)?), digits.get(4..)?) };
    let year = year.filter(|y| *y != NO_YEAR);
    let month: u32 = rest.get(..2)?.parse().ok()?;
    let day: u32 = rest.get(2..4)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(match year {
        Some(y) => format!("{y}-{month:02}-{day:02}"),
        None => format!("--{month:02}-{day:02}"),
    })
}

/// The `YYYY-MM-DD` to send to Exchange: a day-and-month birthday gets the placeholder year.
pub fn birthday_for_exchange(v: &str) -> Option<String> {
    let b = birthday_of(v)?;
    Some(match b.strip_prefix("--") {
        Some(day) => format!("{NO_YEAR}-{day}"),
        None => b,
    })
}

/// The longest rest of `N` kept (a name's other parts are a few words): a longer one is read
/// without it rather than growing the cache by what a stranger's card carries.
const MAX_NAME_REST: usize = 1024;

/// The most e-mail addresses, phone numbers and postal addresses a card keeps: what is read from
/// a file or a server, and what is written back by the contact form, so a card read in full is
/// never written back cut short.
pub const MAX_CARD_EMAILS: usize = 50;
pub const MAX_CARD_PHONES: usize = 50;
pub const MAX_CARD_ADDRESSES: usize = 20;
/// The most web pages, and the most IM addresses, a card keeps (upstream issue #324), and the
/// longest of each, in characters: a longer one is kept as written with the rest of its lines.
pub const MAX_CARD_LINKS: usize = 50;
pub const MAX_LINK_CHARS: usize = 4000;

/// Web pages or IM addresses a server or a file gives as a card holds them: trimmed, on one
/// line, the empty ones and those longer than [`MAX_LINK_CHARS`] left out, at most
/// [`MAX_CARD_LINKS`].
pub fn plain_links<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<Typed> {
    values
        .into_iter()
        .map(|v| v.trim().replace(['\r', '\n'], ""))
        .filter(|v| !v.is_empty() && v.chars().nth(MAX_LINK_CHARS).is_none())
        .take(MAX_CARD_LINKS)
        .map(|value| Typed { value, kind: String::new() })
        .collect()
}

/// A person or organisation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub uid: String,
    /// The name as shown (`FN`).
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub given: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub family: String,
    /// The rest of `N` as written (additional names; prefixes; suffixes: `Marie;Dr.;Jr.`),
    /// written back after the family and given names.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name_rest: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emails: Vec<Typed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phones: Vec<Typed>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub org: String,
    /// The department inside the organisation (`ORG`'s second part).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub department: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// What they do (`ROLE`), beside the job title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profession: String,
    /// Where they sit (`X-OFFICE`, as Outlook writes it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub office: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manager: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub assistant: String,
    /// Its web pages (`URL`), each with its kind (`work`, `home`, or none).
    #[serde(default, alias = "web", deserialize_with = "one_or_more", skip_serializing_if = "Vec::is_empty")]
    pub web_pages: Vec<Typed>,
    /// Its instant-messaging addresses (`IMPP`, without the `xmpp:` most are written with), each
    /// with its kind.
    #[serde(default, alias = "im", deserialize_with = "one_or_more", skip_serializing_if = "Vec::is_empty")]
    pub ims: Vec<Typed>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nickname: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub spouse: String,
    /// `YYYY-MM-DD` (or `--MM-DD`), like the birthday.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub anniversary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Postal addresses: work, home, other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<PostalAddress>,
    /// `YYYY-MM-DD` (or `--MM-DD`); empty when not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub birthday: String,
    /// Their picture (`PHOTO`), when the address book carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<Photo>,
    /// The address book's card has a picture too big to keep here (past [`MAX_PHOTO`], or past
    /// what's kept as written, [`MAX_EXTRA`]): it stays the server's, read again from its card
    /// when this one is sent back, rather than lost.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub photo_left_out: bool,
    /// The address book's group has more members than are kept here ([`MAX_GROUP_MEMBERS`]):
    /// written back it would lose them, so it isn't changed here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub members_left_out: bool,
    /// Its categories (`CATEGORIES`), as Categorize puts them on a contact: at most
    /// [`MAX_CARD_CATEGORIES`], each at most [`MAX_CATEGORY_CHARS`] characters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    /// Private (`CLASS:PRIVATE` or `CONFIDENTIAL`, Exchange's `Sensitivity`): someone the
    /// address book is shared with isn't shown it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// Flagged to follow up, as Exchange keeps it on the contact's item. The other servers keep
    /// nowhere for it: the engine keeps theirs on this computer, never in the card it sends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<ContactFlag>,
    /// Other properties, as written (unfolded content lines).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<String>,
    /// The addresses' and numbers' lines as written (`item1.TEL;TYPE=WORK,FAX;PREF=1:…`), by
    /// property and value (`TEL:+1 555 0100`, and which of that value it is): written back so,
    /// with all their types, their preference and their group, while they're of the kind read
    /// from them; the postal addresses' by what they say. The lines of the fields read from one
    /// line each (the name, the organization, the job title, the note, the birthday…) by
    /// property alone (`ORG`), and the categories' lines: written back as they were while they
    /// still say what the card does.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub as_written: BTreeMap<String, String>,
    /// `3.0` for a card read as vCard 3.0, written back so: the lines kept as written are 3.0's
    /// (a photo's `ENCODING=b`, `TYPE=pref`), which a 4.0 card can't hold. Else 4.0.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
}

/// The most categories a card keeps, and the longest name of one, in characters: what's read
/// from a file or a server, and what a command puts on it.
pub const MAX_CARD_CATEGORIES: usize = 20;
pub const MAX_CATEGORY_CHARS: usize = 100;

/// A contact flagged to follow up: the day it's due (`YYYY-MM-DD`; empty: no day), and whether
/// it's done (Mark complete).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContactFlag {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub due: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

/// Categories as a card keeps them: trimmed, on one line, none empty, none twice (in any case),
/// at most [`MAX_CARD_CATEGORIES`] of at most [`MAX_CATEGORY_CHARS`] characters.
pub fn card_categories<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        if out.len() >= MAX_CARD_CATEGORIES {
            break;
        }
        let n: String = n.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(MAX_CATEGORY_CHARS).collect();
        let n = n.trim().to_string();
        if !n.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
            out.push(n);
        }
    }
    out
}

/// A contact's picture, as `PHOTO` carries it: base64 (the form a vCard line holds), and what
/// kind of picture it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Photo {
    /// `image/jpeg`, `image/png`…
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub media: String,
    /// The picture, base64, as written.
    pub base64: String,
}

impl Photo {
    /// The picture's bytes, when they decode and aren't larger than `max` (a picture from a
    /// server is hostile input: a wrong size or alphabet means none).
    pub fn bytes(&self, max: usize) -> Option<Vec<u8>> {
        let data = base64_decode(&self.base64)?;
        (!data.is_empty() && data.len() <= max).then_some(data)
    }
}

/// Largest photo kept from an address book, decoded. A card that carries more is read without
/// its picture rather than growing the cache without bound: the line is kept as written only
/// within [`MAX_EXTRA`], else left out ([`Card::photo_left_out`]).
pub const MAX_PHOTO: usize = 512 * 1024;

/// The most bytes of a card's lines kept as written with no field of their own ([`Card::extra`]),
/// its files apart ([`MAX_CARD_FILES`]): every card is in memory, and in the file written again at
/// each change of a contact or an appointment.
pub const MAX_EXTRA: usize = 64 << 10;

/// The most bytes of a card's files' lines kept (`X-QUATRELLE-ATTACH`,
/// [`pim::files`](crate::pim::files)): what a `.pst` import keeps of files at most, so a card
/// written with them reads back whole.
pub const MAX_CARD_FILES: usize = 8 << 20;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 as vCard writes it (standard alphabet, padding optional, whitespace ignored). `None`
/// when a character isn't base64, or the answer would be absurdly large.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
        if out.len() > 16 << 20 {
            return None;
        }
    }
    Some(out)
}

/// Base64 for a vCard line: standard alphabet, padded, no line breaks (folding comes later).
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

impl Card {
    /// The name to show: `FN`, else the first, middle and family names of `N`, else the first
    /// address. A card with none of these, nor more of a name than a middle one, goes by that, a
    /// nickname, its company, then a number. Those come after the
    /// address: the name is written with it in the messages sent to them, and is one the warnings
    /// know them by, which neither a nickname of the user's own nor a company is.
    pub fn display(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.trim().to_string();
        }
        let [additional, _, _] = self.name_extras();
        let (given, middle, family) = (self.given.trim(), additional.trim(), self.family.trim());
        let names = if given.is_empty() && family.is_empty() { String::new() } else { [given, middle, family].join(" ") };
        let names = names.split_whitespace().collect::<Vec<_>>().join(" ");
        let value = |list: &[Typed]| list.iter().map(|x| x.value.trim()).find(|v| !v.is_empty()).unwrap_or_default().to_string();
        [names, value(&self.emails), additional, self.nickname.clone(), self.org.clone(), value(&self.phones)]
            .iter()
            .map(|name| name.trim())
            .find(|name| !name.is_empty())
            .unwrap_or_default()
            .to_string()
    }

    /// The first and family names alone, when the name shown has the middle one too: how most people
    /// sign, so whoever wears it is looked at as whoever wears the whole.
    pub fn short_name(&self) -> Option<String> {
        let [additional, _, _] = self.name_extras();
        let (given, middle, family) = (self.given.trim(), additional.trim(), self.family.trim());
        if given.is_empty() || middle.is_empty() || family.is_empty() {
            return None;
        }
        let whole = crate::lookalike::name_key(&format!("{given} {middle} {family}"));
        (crate::lookalike::name_key(&self.display()) == whole).then(|| format!("{given} {family}"))
    }

    /// The parts of the name beyond the first and family names, as plain text: the additional
    /// names (a middle name), the prefix (`Dr.`) and the suffix (`Jr.`).
    pub fn name_extras(&self) -> [String; 3] {
        let mut parts = components(&self.name_rest).into_iter();
        std::array::from_fn(|_| parts.next().unwrap_or_default())
    }

    /// Forget the lines kept as written of the addresses, numbers and postal addresses no longer
    /// on the card.
    pub fn drop_unused_lines(&mut self) {
        let mut used = std::collections::BTreeSet::new();
        for (prop, list) in [("EMAIL", &self.emails), ("TEL", &self.phones), ("URL", &self.web_pages), ("IMPP", &self.ims)] {
            for (i, t) in list.iter().enumerate() {
                let nth = list.get(..i).unwrap_or_default().iter().filter(|x| x.value == t.value).count();
                used.insert(nth_key(&written_key(prop, &t.value), nth));
            }
        }
        for (i, a) in self.addresses.iter().enumerate() {
            let nth = self.addresses.get(..i).unwrap_or_default().iter().filter(|b| address_key(b) == address_key(a)).count();
            used.insert(nth_key(&address_key(a), nth));
        }
        let lists = ["EMAIL:", "TEL:", "ADR:", "URL:", "IMPP:"];
        self.as_written.retain(|k, _| !lists.iter().any(|p| k.starts_with(p)) || used.contains(k));
    }

    /// The card's picture set to `data`, a picture of `kind` (`png`, `jpeg`, `gif`, `webp`), or
    /// taken away (`None`; upstream issue #307). The card then has that one `PHOTO`, any it had
    /// (inline or at a web address) gone, written in its own version's form: 4.0's `data:` URI
    /// (its comma escaped, as a 4.0 value's are), 3.0's `ENCODING=b`. The kind isn't checked
    /// here: the command does that.
    pub fn set_photo(&mut self, photo: Option<(&str, &[u8])>) {
        self.photo = photo.map(|(kind, data)| {
            let kind: String = kind.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.')).collect();
            let media = if kind.is_empty() { "image/jpeg".to_string() } else { format!("image/{}", kind.to_ascii_lowercase()) };
            Photo { media, base64: base64_encode(data) }
        });
    }

    /// Set the additional names, prefix and suffix (what Exchange and Graph keep in fields of
    /// their own, the contact form's Middle name, Title and Suffix), as [`Card::name_rest`] writes
    /// them: each unchanged stays as written (a list, `Marie,Anne`), and what `N` had past them (a
    /// later vCard's parts) is kept (upstream issue #324).
    pub fn set_name_extras(&mut self, additional: &str, prefix: &str, suffix: &str) {
        let now = [additional, prefix, suffix].map(str::trim);
        let shown = self.name_extras();
        if shown.iter().zip(now).all(|(a, b)| a.trim() == b) {
            return;
        }
        let rest = self.name_rest.replace(['\r', '\n'], "");
        let mut cuts = vec![0];
        cuts.extend(separators(&rest).into_iter().map(|at| at + 1));
        let written = |i: usize| -> &str {
            let from = cuts.get(i).copied();
            let to = cuts.get(i + 1).map_or(rest.len(), |c| c.saturating_sub(1));
            from.and_then(|f| rest.get(f..to)).unwrap_or_default()
        };
        // A part typed: escaped, at most a third of the longest rest kept.
        let typed = |p: &str| {
            let mut out = String::new();
            for ch in p.chars() {
                let e = esc(ch.encode_utf8(&mut [0; 4]));
                if out.len() + e.len() >= MAX_NAME_REST / 3 {
                    break;
                }
                out.push_str(&e);
            }
            out
        };
        let parts: Vec<String> = (0..3)
            .map(|i| match (shown.get(i), now.get(i)) {
                (Some(was), Some(n)) if was.trim() == *n => written(i).to_string(),
                (_, n) => typed(n.copied().unwrap_or_default()),
            })
            .collect();
        let mut joined = parts.join(";");
        if let Some(more) = after_components(&rest, 3) {
            joined = format!("{joined};{more}");
        }
        // Too long to be read back (a part kept beside a long one typed): the parts alone.
        if joined.len() > MAX_NAME_REST {
            joined = now.map(typed).join(";");
        }
        self.name_rest = if joined.chars().all(|c| c == ';') { String::new() } else { joined };
    }

    /// Whether the card matches a search (name, organisation and department or any address,
    /// case-insensitive, accents read away as the mail search reads them).
    pub fn matches(&self, q: &str) -> bool {
        use crate::search::fold_word;
        let q = fold_word(q.trim());
        let has = |text: &str| fold_word(text).contains(q.as_ref());
        q.is_empty()
            || has(&self.display())
            || has(&self.org)
            || has(&self.department)
            || self.emails.iter().any(|e| has(&e.value))
            || self.phones.iter().any(|p| p.value.replace(' ', "").contains(&q.replace(' ', "")))
    }
}

#[cfg(test)]
mod tests;
