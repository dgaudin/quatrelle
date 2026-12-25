// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Reading cards: every card in a text, its fields read and the rest of its lines kept.

use std::io::BufRead;

use super::written::{
    address_key, address_of, charset_of, im_of, keep_written, kind, later_line, name_of, nickname_of, note_of, nth_key, org_of, params_of,
    private_of, prop_of, quoted_printable, quoted_printable_line, reread_head, split_line, text_of, uri_of, written_key,
};
use super::*;

/// The properties read into one field each: the first of each that says something; another (a
/// title in a second language) is kept as written with the rest ([`Card::extra`]).
const ONE_EACH: [&str; 15] = [
    "FN",
    "N",
    "ORG",
    "TITLE",
    "ROLE",
    "NOTE",
    "BDAY",
    "NICKNAME",
    "X-OFFICE",
    "X-MANAGER",
    "X-ASSISTANT",
    "X-SPOUSE",
    "ANNIVERSARY",
    "PHOTO",
    "CLASS",
];

/// Whether a line of one of [`ONE_EACH`] says nothing its field would hold (`TITLE:`, a birthday
/// that isn't a day, a link to a picture): it's kept with the rest, as a field it would be lost.
fn says_nothing(prop: &str, value: &str, params: &[(String, String)]) -> bool {
    match prop {
        "NOTE" | "CLASS" => value.trim().is_empty(),
        "NICKNAME" => nickname_of(value).trim().is_empty(),
        "ORG" => org_of(value) == Default::default(),
        "BDAY" | "ANNIVERSARY" => birthday_of(value).is_none(),
        "PHOTO" => photo_of(value, params).is_none(),
        "N" => false,
        _ => text_of(value).is_empty(),
    }
}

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
pub(super) fn photo_of(value: &str, params: &[(String, String)]) -> Option<Photo> {
    // A 4.0 value's escapes undone (`base64\,`, as RFC 6350's erratum 3845 writes it, and `\;`,
    // as Radicale writes it back): the comma left escaped, the value would be read with the
    // backslash in its media type, and a semicolon escaped the head would not say `base64`.
    let value = value.trim().replace("\\,", ",").replace("\\;", ";");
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

/// Keep `raw` with the lines read into no field ([`Card::extra`]): 200 at most (a group's
/// `members` apart), and `max` bytes of its kind (`kept` so far). Whether it was.
fn keep_extra(c: &mut Card, raw: &str, kept: &mut usize, max: usize, members: usize) -> bool {
    let room = c.extra.len().saturating_sub(members) < 200 && kept.saturating_add(raw.len()) <= max;
    if room {
        *kept = kept.saturating_add(raw.len());
        c.extra.push(raw.to_string());
    }
    room
}

/// The first `PHOTO` line of a card's text, unfolded, as written: the picture a card left out
/// ([`Card::photo_left_out`]) goes back with it.
pub fn photo_line(text: &str) -> Option<String> {
    unfold(text).into_iter().find(|raw| {
        split_line(raw)
            .is_some_and(|(head, _)| head.split(';').next().unwrap_or("").rsplit('.').next().unwrap_or("").trim().eq_ignore_ascii_case("PHOTO"))
    })
}

/// A card being read, a line at a time.
#[derive(Default)]
struct Assembler {
    cur: Option<Card>,
    /// It's a vCard 2.1, whose lines no later version has as they are ([`later_line`]).
    old: bool,
    /// Those of [`ONE_EACH`] read into the card's fields, and its `CATEGORIES` lines read.
    read: Vec<&'static str>,
    category_lines: usize,
    /// The bytes of the card's lines kept as written ([`keep_extra`]), and of its files'.
    extra_bytes: usize,
    file_bytes: usize,
    /// A group's members' lines kept, and their bytes.
    members: usize,
    member_bytes: usize,
}

impl Assembler {
    /// Take in a content line, unfolded: the card, when it's the one that ends it.
    fn line(&mut self, raw: &str) -> Option<Card> {
        let (head, value) = split_line(raw)?;
        let decoded;
        let value = if quoted_printable_line(head) {
            decoded = quoted_printable(value, charset_of(head));
            decoded.as_str()
        } else {
            value
        };
        // Properties may carry a group prefix (`item1.EMAIL`); 3.0 has no `ANNIVERSARY`, and some
        // write it `X-ANNIVERSARY`.
        let name = head.split(';').next().unwrap_or("").rsplit('.').next().unwrap_or("").trim().to_ascii_uppercase();
        let name = if name == "X-ANNIVERSARY" { "ANNIVERSARY".to_string() } else { name };
        let params = params_of(head);
        match name.as_str() {
            "BEGIN" if value.trim().eq_ignore_ascii_case("VCARD") => {
                *self = Assembler { cur: Some(Card::default()), ..Default::default() };
            }
            "END" if value.trim().eq_ignore_ascii_case("VCARD") => return self.cur.take(),
            _ => {
                let c = self.cur.as_mut()?;
                let later = if self.old { later_line(head, value, &params) } else { None };
                let raw = later.as_deref().unwrap_or(raw);
                let one = ONE_EACH.iter().copied().find(|p| *p == name).filter(|p| !self.read.contains(p) && !says_nothing(p, value, &params));
                let first = one.is_some();
                match name.as_str() {
                    "VERSION" if value.trim() == "3.0" => c.version = "3.0".into(),
                    // Written again as 3.0, which has all that 2.1 does.
                    "VERSION" if value.trim() == "2.1" => (c.version, self.old) = ("3.0".into(), true),
                    "VERSION" | "PRODID" | "REV" => {}
                    "UID" => c.uid = crate::ical::stored_uid(value),
                    "FN" if first => c.name = text_of(value),
                    "N" if first => (c.family, c.given, c.name_rest) = name_of(value),
                    "EMAIL" if c.emails.len() < MAX_CARD_EMAILS && !value.trim().is_empty() => {
                        let t = Typed { value: value.trim().to_string(), kind: kind(&params) };
                        let nth = c.emails.iter().filter(|e| e.value == t.value).count();
                        keep_written(c, &nth_key(&written_key("EMAIL", &t.value), nth), raw, &params);
                        c.emails.push(t);
                    }
                    "TEL" if c.phones.len() < MAX_CARD_PHONES && !value.trim().is_empty() => {
                        let v = value.trim();
                        let t = Typed { value: v.strip_prefix("tel:").unwrap_or(v).to_string(), kind: kind(&params) };
                        let nth = c.phones.iter().filter(|p| p.value == t.value).count();
                        keep_written(c, &nth_key(&written_key("TEL", &t.value), nth), raw, &params);
                        c.phones.push(t);
                    }
                    "ORG" if first => (c.org, c.department) = org_of(value),
                    "TITLE" if first => c.title = text_of(value),
                    "ROLE" if first => c.profession = text_of(value),
                    // Web pages and IM addresses, each line kept as written as a number's is.
                    "URL" | "IMPP" if !uri_of(value).is_empty() => {
                        let (list, v) = if name == "URL" { (&c.web_pages, uri_of(value)) } else { (&c.ims, im_of(value)) };
                        if list.len() >= MAX_CARD_LINKS || v.is_empty() || v.chars().nth(MAX_LINK_CHARS).is_some() {
                            keep_extra(c, raw, &mut self.extra_bytes, MAX_EXTRA, self.members);
                            return None;
                        }
                        let nth = list.iter().filter(|t| t.value == v).count();
                        keep_written(c, &nth_key(&written_key(&name, &v), nth), raw, &params);
                        let t = Typed { value: v, kind: kind(&params) };
                        if name == "URL" { c.web_pages.push(t) } else { c.ims.push(t) }
                    }
                    "NICKNAME" if first => c.nickname = nickname_of(value),
                    "ANNIVERSARY" if first => c.anniversary = birthday_of(value).unwrap_or_default(),
                    "X-OFFICE" if first => c.office = text_of(value),
                    "X-MANAGER" if first => c.manager = text_of(value),
                    "X-ASSISTANT" if first => c.assistant = text_of(value),
                    "X-SPOUSE" if first => c.spouse = text_of(value),
                    "PHOTO" if first => c.photo = photo_of(value, &params),
                    "NOTE" if first => c.note = note_of(value),
                    // One with nothing but its parameters (a label alone) is kept with the rest.
                    "ADR" if c.addresses.len() < MAX_CARD_ADDRESSES && !address_of(value).is_empty() => {
                        let a = PostalAddress { kind: kind(&params), ..address_of(value) };
                        let nth = c.addresses.iter().filter(|b| address_key(b) == address_key(&a)).count();
                        keep_written(c, &nth_key(&address_key(&a), nth), raw, &params);
                        c.addresses.push(a);
                    }
                    "BDAY" if first => c.birthday = birthday_of(value).unwrap_or_default(),
                    // Each line read, and kept as written: they go back as they were while the
                    // categories are what they gave.
                    "CATEGORIES" if self.category_lines < MAX_CARD_CATEGORIES => {
                        let all = list_values(value);
                        let names = c.categories.iter().map(String::as_str).chain(all.iter().map(String::as_str));
                        c.categories = card_categories(names);
                        keep_written(c, &nth_key("CATEGORIES", self.category_lines), raw, &params);
                        self.category_lines += 1;
                    }
                    "CLASS" if first => c.private = private_of(value),
                    // And those past what the fields hold (a 51st number, a second title), and
                    // its files, within their own bound. A picture too big stays the server's.
                    n if super::groups::is_member_prop(n) => {
                        let room = self.members < MAX_GROUP_MEMBERS && self.member_bytes.saturating_add(raw.len()) <= MAX_MEMBER_BYTES;
                        if room {
                            self.members += 1;
                            self.member_bytes = self.member_bytes.saturating_add(raw.len());
                            c.extra.push(raw.to_string());
                        } else {
                            c.members_left_out = true;
                        }
                        return None;
                    }
                    _ => {
                        let (kept, max) =
                            if name == "X-QUATRELLE-ATTACH" { (&mut self.file_bytes, MAX_CARD_FILES) } else { (&mut self.extra_bytes, MAX_EXTRA) };
                        if !keep_extra(c, raw, kept, max, self.members) && name == "PHOTO" {
                            c.photo_left_out = true;
                        }
                        return None;
                    }
                }
                if let Some(p) = one {
                    self.read.push(p);
                    keep_written(c, p, raw, &params);
                }
            }
        }
        None
    }
}

/// Read every card in a text (one `.vcf` can hold many), from its first [`MAX_INPUT`] bytes.
pub fn parse(text: &str) -> Vec<Card> {
    let mut cards = Vec::new();
    let mut card = Assembler::default();
    for raw in unfold(text) {
        if let Some(c) = card.line(&raw)
            && cards.len() < 50_000
        {
            cards.push(c);
        }
    }
    cards
}

/// Read a file's cards one at a time, whatever its length: an address book with its pictures is
/// more than is held at once. `on` is given each, `None` for one that can't be (longer than
/// [`MAX_INPUT`], or never ended), and answers whether to go on.
pub fn read_each(file: &mut impl BufRead, mut on: impl FnMut(Option<Card>) -> bool) -> std::io::Result<()> {
    let mut card = Assembler::default();
    let mut lines = Unfold::default();
    // The bytes of the card's lines, and whether they're not all here.
    let (mut held, mut short) = (0usize, false);
    let mut physical = Vec::new();
    loop {
        let more = bounded_line(file, &mut physical, &mut lines)?;
        let line = if more {
            let text = String::from_utf8_lossy(&physical);
            lines.push(text.strip_suffix('\r').unwrap_or(&text))
        } else {
            lines.line.take()
        };
        if let Some(line) = line {
            let begins = is_a_cards(&line.text, "BEGIN");
            if begins {
                // One begun before the last one ended: that one is lost.
                if card.cur.is_some() && !on(None) {
                    return Ok(());
                }
                (held, short) = (0, false);
            }
            held = held.saturating_add(line.text.len());
            short |= line.short || held > MAX_INPUT;
            // Once it can't be whole, only its end is looked for.
            let read = begins || !short || is_a_cards(&line.text, "END");
            if let Some(c) = read.then(|| card.line(&line.text)).flatten()
                && !on((!short).then_some(c))
            {
                return Ok(());
            }
        }
        if !more {
            if card.cur.is_some() {
                on(None);
            }
            return Ok(());
        }
    }
}

/// Whether a content line is a card's `BEGIN` or `END` (`what`).
fn is_a_cards(line: &str, what: &str) -> bool {
    let tail = line.trim_end();
    tail.get(tail.len().saturating_sub(5)..).is_some_and(|end| end.eq_ignore_ascii_case("VCARD"))
        && split_line(line).is_some_and(|(head, value)| prop_of(head) == what && value.trim().eq_ignore_ascii_case("VCARD"))
}

/// The shortest a line is cut at: enough for the one that ends a card past its bound.
const SHORT_LINE: usize = 256;

/// The next line of `file` in `line`, without its end, as much of it as `lines` has room for.
/// Whether there was one.
fn bounded_line(file: &mut impl BufRead, line: &mut Vec<u8>, lines: &mut Unfold) -> std::io::Result<bool> {
    line.clear();
    let most = MAX_INPUT.saturating_sub(lines.line.as_ref().map_or(0, |l| l.text.len())).max(SHORT_LINE);
    let mut any = false;
    lines.short = false;
    loop {
        let piece = match file.fill_buf() {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            piece => piece?,
        };
        if piece.is_empty() {
            return Ok(any);
        }
        any = true;
        let end = piece.iter().position(|b| *b == b'\n');
        let content = piece.get(..end.unwrap_or(piece.len())).unwrap_or_default();
        let taken = content.get(..content.len().min(most.saturating_sub(line.len()))).unwrap_or_default();
        lines.short |= taken.len() < content.len();
        line.extend_from_slice(taken);
        let used = end.map_or(piece.len(), |at| at.saturating_add(1));
        file.consume(used);
        if end.is_some() {
            return Ok(true);
        }
    }
}

/// A content line, unfolded.
#[derive(Default)]
struct Line {
    text: String,
    /// It was longer: the rest was let go of.
    short: bool,
}

/// Lines put back together: one going on in the next ones, or a quoted-printable value broken at
/// a trailing `=`; at most [`MAX_INPUT`] bytes of each.
#[derive(Default)]
struct Unfold {
    /// The line being read: the next one may go on with it.
    line: Option<Line>,
    /// Whether its head says quoted-printable, and whether that head is still open (no colon
    /// yet, and short enough to be one): kept beside the line, so a line growing by continuations
    /// isn't rescanned at each one (1 MiB of `=` lines took seconds).
    qp: bool,
    head_open: bool,
    /// The line taken in next was cut.
    short: bool,
    /// Past the first line, where a file may have a mark of its encoding.
    begun: bool,
}

impl Unfold {
    /// Take in a line as it stands in the text: the one before, once this one isn't its rest.
    fn push(&mut self, l: &str) -> Option<Line> {
        let l = if self.begun { l } else { l.strip_prefix('\u{feff}').unwrap_or(l) };
        self.begun = true;
        if let Some(prev) = self.line.as_mut() {
            // 2.1's quoted-printable values break lines with a trailing `=`, the next line as it is.
            let rest = if prev.text.ends_with('=') && self.qp {
                prev.text.pop();
                Some(l)
            } else {
                l.strip_prefix(' ').or_else(|| l.strip_prefix('\t'))
            };
            if let Some(rest) = rest {
                let room = prev.text.len().saturating_add(rest.len()) <= MAX_INPUT;
                prev.short |= self.short || !room;
                if room {
                    prev.text.push_str(rest);
                }
                (self.qp, self.head_open) = reread_head(&prev.text, self.qp, self.head_open);
                return None;
            }
        }
        (self.qp, self.head_open) = reread_head(l, false, true);
        self.line.replace(Line { text: l.to_string(), short: self.short })
    }
}

/// A text's content lines ([`Unfold`]), from its first [`MAX_INPUT`] bytes.
fn unfold(text: &str) -> Vec<String> {
    // At a character's start (a cut inside one would read the whole text).
    let mut end = MAX_INPUT.min(text.len());
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let mut lines = Unfold::default();
    let text = text.get(..end).unwrap_or_default();
    let mut unfolded: Vec<String> = text.split('\n').filter_map(|l| lines.push(l.strip_suffix('\r').unwrap_or(l))).map(|l| l.text).collect();
    unfolded.extend(lines.line.map(|l| l.text));
    unfolded
}
