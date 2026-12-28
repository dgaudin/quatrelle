// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message as an Outlook message file (`.msg`, MS-OXMSG): the properties an export gives it in
//! a data file ([`super::item`]), in a compound file of its own ([`compound`]).
//!
//! What goes in besides, for the file has to hold the whole message: `Sender` and `Reply-To`,
//! every `To` and `Cc` field, the texts after the body's as files (`ATT00001.txt`, as Exchange
//! makes them), and a message signed with OpenPGP as the signed entity it is, as a message
//! signed with S/MIME already goes; one encrypted with OpenPGP is the two files it came in, which
//! the reader puts together again. What Quatrelle notes for itself in a message's header stays
//! out ([`mime::without_own_fields`]). What can't go in whole, or wouldn't be read back whole, is
//! an error, never a file with something missing.

use outlook_pst::UnicodePstValue;
use quatrelle_model::{EmailAddress, Summary};

use super::calendar::Owner;
use super::files::File;
use super::item::State;
use super::*;

mod compound;
use compound::{Compound, Header};

/// The biggest message made a `.msg`: it is held a few times over while it is.
const MAX_SOURCE: usize = 256 << 20;
/// How many recipients a file holds (MS-OXMSG 2.2.1).
const MAX_RECIPIENTS: usize = 2_048;
/// Said when a message has more of them, or more files than the reader takes; the interface's
/// catalogs know it, as the two below.
pub const TOO_MANY: &str = "this message has more recipients or files than an Outlook message file (.msg) takes: save it as an email (.eml) instead";
/// Said when it is bigger, or has more parts, than what is read whole.
pub const TOO_BIG: &str = "this message is too big, or has too many parts, for an Outlook message file (.msg): save it as an email (.eml) instead";
/// Said when it couldn't be read, or the file made.
pub const NOT_MADE: &str = "this message couldn't be made an Outlook message file (.msg): save it as an email (.eml) instead";

/// The message in `raw`, `s` in its folder's list (a folder of role `role`), as an Outlook message
/// file. `marks`: what only this computer keeps of it, as for [`super::export`].
pub fn message_file(store: &Store, s: &Summary, role: FolderRole, marks: &ExportMarks, raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.len() > MAX_SOURCE {
        return Err(TOO_BIG.into());
    }
    let state = item::state(s, role, marks);
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut file = Compound::new()?;
        message(&mut file, raw, (s.received, state), &owner(store, &s.key.account), "", 0)?;
        file.finish()
    }));
    match made {
        Ok(Ok(file)) => Ok(file),
        Ok(Err(e)) if [TOO_MANY, TOO_BIG].contains(&e.as_str()) => Err(e),
        Ok(Err(e)) => {
            log::warn!("a message couldn't be made a .msg: {e}");
            Err(NOT_MADE.into())
        }
        Err(_) => Err(NOT_MADE.into()),
    }
}

fn int(id: u16, n: i32) -> UnicodePstProperty<'static> {
    UnicodePstProperty::tagged(id, UnicodePstValue::Integer32(n))
}

fn yes(id: u16, b: bool) -> UnicodePstProperty<'static> {
    UnicodePstProperty::tagged(id, UnicodePstValue::Boolean(b))
}

fn text(id: u16, s: &str) -> UnicodePstProperty<'_> {
    UnicodePstProperty::tagged(id, UnicodePstValue::Unicode(s))
}

fn bin(id: u16, b: &[u8]) -> UnicodePstProperty<'_> {
    UnicodePstProperty::tagged(id, UnicodePstValue::Binary(b))
}

/// A person's name as shown: their address without one.
fn shown(a: &EmailAddress) -> &str {
    if a.name.trim().is_empty() { &a.email } else { &a.name }
}

/// Write the message in `raw` in the storage `dir` (`""`: the file's own), `depth` messages down.
fn message(file: &mut Compound, raw: &[u8], (received, state): (i64, State), owner: &Owner, dir: &str, depth: usize) -> Result<(), String> {
    let raw = mime::without_own_fields(raw);
    let raw = raw.as_ref();
    let p = mime::parse(raw).ok_or(NOT_MADE)?;
    let rest = mime::left_out(raw).ok_or(NOT_MADE)?;
    if rest.cut {
        return Err(TOO_BIG.into());
    }
    // Its attached messages come as files with their source (none may be held: `left` 0).
    let mut m = item::owned_in(raw, received, state, owner, &vec![0; depth], None, 0).ok_or(NOT_MADE)?;
    if m.kind.is_none()
        && let Some(s) = crate::exchange::protected::pgp_signed(raw, &p)
    {
        (m.kind, m.meeting, m.body, m.html) = (Some(s.class), None, s.body, s.html);
        m.files = vec![File::Data { name: crate::exchange::protected::P7M.into(), mime: s.mime.into(), cid: None, data: s.data }];
    }
    // The header a data file has no room for, past 256 KB, has some here.
    if m.headers.is_empty() {
        m.headers = item::header_block(raw);
    }
    let mut locations = Vec::new();
    // (One signed or encrypted is its one file.)
    if m.kind.is_none() {
        if m.files.len() != p.attachments.len() {
            return Err(NOT_MADE.into());
        }
        locations = p.attachments.iter().map(|a| a.content_location.clone().unwrap_or_default()).collect();
        m.files.extend(rest.texts.into_iter().map(|t| File::Data { name: t.name, mime: t.mime, cid: None, data: t.data }));
    }
    let lists = [(1, &rest.to), (2, &rest.cc), (3, &rest.bcc)];
    let people: Vec<(i32, &EmailAddress)> = lists.iter().flat_map(|(kind, l)| l.iter().map(|a| (*kind, a))).collect();
    if people.len() > MAX_RECIPIENTS || m.files.len() > crate::msg::MAX_ATTACHMENTS {
        return Err(TOO_MANY.into());
    }
    let html = m.html.as_deref().map(in_utf8);
    let from = p.from;
    let sender = rest.sender.unwrap_or_else(|| from.clone());
    let names = lists.map(|(_, l)| l.iter().map(shown).collect::<Vec<_>>().join("; "));
    // As many names as people, in the same order (MS-OXOMSG 2.2.1.43).
    let answers = (p.reply_to.iter().map(|a| shown(a).replace(';', ",")).collect::<Vec<_>>().join("; "), entry_ids(&p.reply_to)?);
    let (sender_id, from_id) = (entry_id(&sender), entry_id(&from));
    let (sender_key, from_key) = (search_key(&sender), search_key(&from));
    let (prefix, topic) = prefixed(&m.subject);
    let flags = i32::from(m.state.read) | (i32::from(m.state.draft) << 3) | (i32::from(!m.files.is_empty()) << 4);

    let mut props = vec![
        text(0x001A, m.class()),
        text(0x0037, &m.subject),
        text(0x003D, prefix),
        text(0x0E1D, topic),
        text(0x1000, &m.body),
        // PidTagNativeBody, and the code page its HTML and any 8-bit text are in: UTF-8.
        int(0x1016, if html.is_some() { 3 } else { 1 }),
        int(0x3FDE, 65_001),
        int(0x3FFD, 65_001),
        // PidTagStoreSupportMask: STORE_UNICODE_OK, the texts are UTF-16.
        int(0x340D, 0x0004_0000),
        int(0x0E07, flags),
        yes(0x0E1B, !m.files.is_empty()),
        text(0x1035, &m.message_id),
        text(0x0E04, &names[0]),
        text(0x0E03, &names[1]),
        text(0x0E02, &names[2]),
        // Who sent it (PidTagSender…), and for whom it is from (PidTagSentRepresenting…).
        text(0x0C1A, shown(&sender)),
        text(0x0042, shown(&from)),
        text(0x0070, &rest.thread_topic),
    ];
    if let Some(h) = &html {
        props.push(bin(0x1013, h.as_bytes()));
    }
    for (a, id, key, tags) in [
        (&sender, &sender_id, &sender_key, [0x0C1E, 0x0C1F, 0x5D01, 0x0C19, 0x0C1D]),
        (&from, &from_id, &from_key, [0x0064, 0x0065, 0x5D02, 0x0041, 0x003B]),
    ] {
        if !a.email.is_empty() {
            props.extend([text(tags[0], "SMTP"), text(tags[1], &a.email), text(tags[2], &a.email), bin(tags[3], id), bin(tags[4], key)]);
        }
    }
    if !p.reply_to.is_empty() {
        props.extend([text(0x0050, &answers.0), bin(0x004F, &answers.1)]);
    }
    if rest.thread_index.len() >= 22 {
        props.push(bin(0x0071, &rest.thread_index));
    }
    if received > 0 || p.date > 0 {
        props.extend([0x0E06, 0x3007, 0x3008].map(|id| UnicodePstProperty::tagged(id, UnicodePstValue::Time(m.received))));
    }
    // What a data file's message has besides, and a meeting's own.
    let categories: Vec<&str> = m.state.categories.iter().map(String::as_str).collect();
    props.extend(item::properties(&m, &categories));
    let meeting = m.meeting.as_ref().map(|x| (&x.props, pim::lists(&x.props)));
    if let Some((x, lists)) = &meeting {
        props.extend(pim::properties(x, lists));
    }
    let (recipients, files) = (people.len(), m.files.len());
    let header = if depth == 0 { Header::Top { recipients, files } } else { Header::Attached { recipients, files } };
    file.properties(dir, &header, &props, false)?;

    for (i, (kind, a)) in (0..).zip(people) {
        recipient(file, &format!("{dir}/__recip_version1.0_#{i:08X}"), i, kind, a)?;
    }
    let refs = mime::HtmlRefs::new(|| m.html.clone().unwrap_or_default());
    for (i, f) in (0..).zip(&m.files) {
        let File::Data { name, mime: ty, cid, data } = f else { return Err(NOT_MADE.into()) };
        let at = format!("{dir}/__attach_version1.0_#{i:08X}");
        file.storage(&at)?;
        // PidTagObjectType, PidTagAttachNumber, PidTagRenderingPosition (none).
        let mut props = vec![int(0x0FFE, 7), int(0x0E21, i), int(0x370B, -1)];
        // As deep as an import reads them back; one below stays the email it is, a file, as does
        // what is said to be a message and has nothing of one.
        let attached = depth + 1 < crate::pst::MAX_NESTING && ty.eq_ignore_ascii_case("message/rfc822");
        let inner = attached.then(|| mime::parse(data)).flatten().filter(|p| p.date > 0 || !p.subject.is_empty() || !p.from.email.is_empty());
        if let Some(inner) = inner {
            let name = if inner.subject.is_empty() { name.trim_end_matches(".eml") } else { &inner.subject };
            props.extend([int(0x3705, 5), text(0x3001, name)]);
            file.properties(&at, &Header::Part, &props, true)?;
            let at = format!("{at}/__substg1.0_3701000D");
            file.storage(&at)?;
            message(file, data, (0, State { read: true, ..Default::default() }), owner, &at, depth + 1)?;
            continue;
        }
        let extension = name.rfind('.').and_then(|at| name.get(at..)).unwrap_or_default();
        let cid = cid.as_deref().unwrap_or_default().trim().trim_matches(['<', '>']);
        let location = locations.get(usize::try_from(i).unwrap_or(usize::MAX)).map_or("", String::as_str);
        props.extend([int(0x3705, 1), text(0x3001, name), text(0x3704, name), text(0x3707, name), text(0x3703, extension), text(0x370E, ty)]);
        props.extend([text(0x3712, cid), text(0x3713, location), bin(0x3701, data)]);
        let shown = refs.cites(cid) || (!location.is_empty() && refs.shows(None, Some(location)));
        if shown && ty.to_ascii_lowercase().starts_with("image/") {
            // PidTagAttachFlags and PidTagAttachmentHidden, as Outlook has them for a picture that
            // is in the HTML and not beside it. Another file it refers to stays in sight.
            props.extend([int(0x3714, 4), yes(0x7FFE, true)]);
        }
        file.properties(&at, &Header::Part, &props, false)?;
    }
    Ok(())
}

/// Write the recipient `a`, the `n`th, in the storage `at`; `kind`: To, Cc or Bcc.
fn recipient(file: &mut Compound, at: &str, n: i32, kind: i32, a: &EmailAddress) -> Result<(), String> {
    file.storage(at)?;
    let (id, key) = (entry_id(a), search_key(a));
    let mut props = vec![int(0x0C15, kind), int(0x3000, n), int(0x0FFE, 6), int(0x3900, 0), yes(0x0E0F, true), text(0x3001, shown(a))];
    if !a.email.is_empty() {
        props.extend([text(0x3002, "SMTP"), text(0x3003, &a.email), text(0x39FE, &a.email), bin(0x0FFF, &id), bin(0x300B, &key)]);
    }
    file.properties(at, &Header::Part, &props, false)
}

/// Who `a` is, as Outlook keeps someone in no address book.
fn entry_id(a: &EmailAddress) -> Vec<u8> {
    crate::pst::one_off_entry_id(shown(a), &a.email)
}

/// [`entry_id`] of each of `list`, one after the other, each on four bytes (MS-OXCDATA 2.3.3).
fn entry_ids(list: &[EmailAddress]) -> Result<Vec<u8>, String> {
    let size = |n: usize| u32::try_from(n).map(u32::to_le_bytes).map_err(|_| TOO_BIG);
    let mut ids = Vec::new();
    for id in list.iter().map(entry_id) {
        ids.resize(ids.len().next_multiple_of(4), 0);
        ids.extend(size(id.len())?);
        ids.extend(id);
    }
    Ok([size(list.len())?.as_slice(), &size(ids.len())?, &ids].concat())
}

/// How Outlook finds `a` among people: its kind of address and the address, in capitals.
fn search_key(a: &EmailAddress) -> Vec<u8> {
    format!("SMTP:{}\0", a.email).to_ascii_uppercase().into_bytes()
}

/// A subject's prefix (`Re: `: at most three letters, MS-OXCMSG 2.2.1.9) and the rest.
fn prefixed(subject: &str) -> (&str, &str) {
    match subject.split_once(": ") {
        Some((p, _)) if (1..=3).contains(&p.chars().count()) && p.chars().all(char::is_alphabetic) => subject.split_at(p.len() + 2),
        _ => ("", subject),
    }
}

/// `html`, which goes in as UTF-8, saying so where its head names another charset.
fn in_utf8(html: &str) -> String {
    let mut out = html.to_string();
    let head = html.get(..html.len().min(4096)).unwrap_or(html).to_ascii_lowercase();
    for (at, _) in head.rmatch_indices("charset=") {
        let tag = head.get(..at).and_then(|h| h.rfind('<')).and_then(|t| head.get(t..)).unwrap_or_default();
        let start = at + "charset=".len();
        let value = html.get(start..).unwrap_or_default();
        let named = value.trim_start_matches(['"', '\'']);
        let len = named.find(|c: char| !(c.is_ascii_alphanumeric() || "-_:.".contains(c))).unwrap_or(named.len());
        if tag.starts_with("<meta") && len > 0 {
            let start = start + value.len() - named.len();
            out.replace_range(start..start + len, "utf-8");
        }
    }
    out
}

#[cfg(test)]
mod tests;
