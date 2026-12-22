// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake server's MAPI operations ([MS-OXCROPS] 2.2), read and answered on the mailbox the
//! fake EWS shows: a logon, ids made short, a message opened, a property set, saved, submitted,
//! called off, let go of. Anything else is refused (`ecNotSupported`).

use super::*;

/// The store's own GUID, which its counters belong to (its `ReplGuid`, `ReplId` 1).
pub const STORE_GUID: [u8; 16] = *b"contoso-store-01";

const NOT_FOUND: u32 = 0x8004_010F;
const NOT_SUPPORTED: u32 = 0x8004_0102;
const NOT_IN_QUEUE: u32 = 0x8004_0601;
const NULL_OBJECT: u32 = 0x4B9;
const WRONG_SERVER: u32 = 0x478;

/// What a session's handles stand for.
#[derive(Default)]
pub(crate) struct Objects(Vec<Object>);

enum Object {
    Gone,
    Store,
    Message { item: String, sent: bool },
}

/// The folders a logon lists, by their distinguished ids where the fake has them.
const LISTED: [&str; 13] = ["", "", "", "msgfolderroot", "inbox", "outbox", "sentitems", "deleteditems", "", "", "", "", ""];

/// A short id: `ReplId` 1, then the counter.
fn short(id: &str) -> [u8; 8] {
    let mut b = counter(id).to_be_bytes();
    b[0] = 1;
    b[1] = 0;
    b
}

/// The operations of a request, read one after the other.
struct Asked<'a>(&'a [u8]);

impl<'a> Asked<'a> {
    fn next(&mut self, n: usize) -> Option<&'a [u8]> {
        let got = self.0.get(..n)?;
        self.0 = &self.0[n..];
        Some(got)
    }
    fn long(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.next(4)?.try_into().ok()?))
    }
    fn short(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.next(2)?.try_into().ok()?))
    }
}

/// An operation's answer: its id, its handle's place, what it returned, and what follows.
pub(crate) fn answer(rop: u8, index: u8, value: u32, more: &[u8]) -> Vec<u8> {
    let mut a = vec![rop, index];
    a.extend(value.to_le_bytes());
    a.extend(more);
    a
}

/// Answers and handles as one buffer.
pub(crate) fn answered(answers: &[Vec<u8>], handles: &[u32]) -> Vec<u8> {
    let all = answers.concat();
    let mut b = (all.len() as u16 + 2).to_le_bytes().to_vec();
    b.extend(all);
    handles.iter().for_each(|h| b.extend(h.to_le_bytes()));
    b
}

/// What follows a logon's `ReturnValue`, its folders' short ids given ([MS-OXCSTOR] 2.2.1.1.3).
pub(crate) fn logon_answer(folders: &[[u8; 8]; 13], guid: [u8; 16]) -> Vec<u8> {
    let mut m = vec![0x01];
    m.extend(folders.concat());
    m.push(0x07);
    m.extend(guid);
    m.extend([1, 0]);
    m.extend(STORE_GUID);
    m.extend([0; 20]);
    m
}

/// The operations' ids and their handles, of a request's buffer: what the client asked, told back.
pub(crate) fn split(held: &[u8]) -> Option<(Vec<u8>, Vec<u32>)> {
    let size = usize::from(u16::from_le_bytes(held.get(..2)?.try_into().ok()?));
    let table = held.get(size..).filter(|t| t.len() % 4 == 0)?;
    let handles = table.chunks(4).map(|h| u32::from_le_bytes([h[0], h[1], h[2], h[3]])).collect();
    Some((held.get(2..size)?.to_vec(), handles))
}

impl Data {
    /// Carry out a request's operations: their ids, and their answers (`None`: the answer lost on
    /// the way). `None` when they aren't written as the specifications have them.
    #[allow(clippy::type_complexity)]
    pub(super) fn rops(&mut self, objects: &mut Objects, held: &[u8]) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        let (ops, mut handles) = split(held)?;
        let script = self.mapi.script.clone();
        let refused = |rop: u8| script.refused.filter(|(r, _)| *r == rop).map(|(_, v)| v);
        let submits = ops.windows(4).any(|w| w == [0x32, 0, 1, 0] || w == [0x32, 0, 1, 2]);
        if submits && super::super::super::server::take_one(&mut self.mapi.script.dropped) {
            return Some((vec![0x32], None));
        }
        let mut asked = Asked(&ops);
        let (mut ids, mut out) = (Vec::new(), Vec::new());
        while !asked.0.is_empty() {
            let head = asked.next(3)?;
            let (rop, logon, index) = (head[0], head[1], head[2]);
            if logon != 0 {
                return None;
            }
            ids.push(rop);
            let handle = handles.get(usize::from(index)).copied()?;
            let object = usize::try_from(handle).ok().and_then(|h| objects.0.get(h));
            match rop {
                0xFE => {
                    if asked.next(1)? != [1] || asked.long()? != 0x0100_0000 || asked.long()? != 0 {
                        return None;
                    }
                    let len = usize::from(asked.short()?);
                    let dn = asked.next(len)?;
                    if dn.last() != Some(&0) || handle != u32::MAX {
                        return None;
                    }
                    if script.wrong_server {
                        let mut more = vec![1, 6];
                        more.extend(b"other\0");
                        out.push(answer(rop, index, WRONG_SERVER, &more));
                        continue;
                    }
                    if let Some(v) = refused(rop) {
                        out.push(answer(rop, index, v, &[]));
                        continue;
                    }
                    let folders = LISTED.map(|known| {
                        let f = self.folders.iter().find(|f| !known.is_empty() && f.owner.is_empty() && f.known.as_deref() == Some(known));
                        f.map(|f| short(&f.id)).unwrap_or([1, 0, 0, 0, 0, 0, 0xFF, 0xFF])
                    });
                    handles[usize::from(index)] = objects.0.len() as u32;
                    objects.0.push(Object::Store);
                    out.push(answer(rop, index, 0, &logon_answer(&folders, MAILBOX_GUID)));
                }
                0x44 => {
                    let id = asked.next(24)?;
                    let known = id[..16] == STORE_GUID && id[22..] == [0, 0] && matches!(object, Some(Object::Store));
                    let mut made = vec![1, 0];
                    made.extend(&id[16..22]);
                    let value = refused(rop).unwrap_or(if known { 0 } else { NOT_FOUND });
                    out.push(answer(rop, index, value, if value == 0 { &made } else { &[] }));
                }
                0x03 => {
                    let to = usize::from(asked.next(1)?[0]);
                    let page = asked.short()?;
                    let folder: [u8; 8] = asked.next(8)?.try_into().ok()?;
                    let write = asked.next(1)? == [1];
                    let message: [u8; 8] = asked.next(8)?.try_into().ok()?;
                    if page != 0x0FFF || !write || handles.get(to) != Some(&u32::MAX) || !matches!(object, Some(Object::Store)) {
                        return None;
                    }
                    let found = self.items.iter().find(|i| short(&i.id) == message && short(&i.folder) == folder).map(|i| i.id.clone());
                    match (refused(rop), found) {
                        (Some(v), _) => out.push(answer(rop, to as u8, v, &[])),
                        (None, None) => out.push(answer(rop, to as u8, NOT_FOUND, &[])),
                        (None, Some(item)) => {
                            handles[to] = objects.0.len() as u32;
                            objects.0.push(Object::Message { item, sent: false });
                            // The subject and the recipients, as long as they are.
                            out.push(answer(rop, to as u8, 0, b"\x01\x01\x04R\0e\0port\0\x02\0\x05\0\0\0\0"));
                        }
                    }
                }
                0x0A => {
                    let size = usize::from(asked.short()?);
                    let mut value = Asked(asked.next(size)?);
                    if value.short()? != 1 || value.long()? != 0x6740_00FB || value.short()? != 21 {
                        return None;
                    }
                    let id = value.next(21)?;
                    let folder = self.folders.iter().find(|f| f.owner.is_empty() && f.known.as_deref() == Some("sentitems")).map(|f| short(&f.id));
                    if !value.0.is_empty() || id[0] != 1 || Some(&id[1..9]) != folder.as_ref().map(|f| &f[..]) || id[9..] != [0; 12] {
                        return None;
                    }
                    let value = refused(rop).unwrap_or(0);
                    if let (0, Some(Object::Message { sent, .. })) = (value, objects.0.get_mut(handle as usize)) {
                        *sent = true;
                    }
                    out.push(answer(rop, index, value, if value == 0 { &[0, 0] } else { &[] }));
                }
                0x0C => {
                    let more = asked.next(2)?;
                    if more != [1, 2] {
                        return None;
                    }
                    let id = match object {
                        Some(Object::Message { item, .. }) => Some(short(item)),
                        _ => None,
                    };
                    let value = refused(rop).unwrap_or(if id.is_some() { 0 } else { NULL_OBJECT });
                    let mut said = vec![more[0]];
                    said.extend(id.unwrap_or_default());
                    out.push(answer(rop, index, value, if value == 0 { &said } else { &[] }));
                }
                0x32 => {
                    let flags = asked.next(1)?[0];
                    let message = match object {
                        Some(Object::Message { item, sent }) => Some((item.clone(), *sent)),
                        _ => None,
                    };
                    let value = match (refused(rop), message) {
                        (Some(v), _) => v,
                        (None, None) => NULL_OBJECT,
                        (None, Some((item, sent))) => self.submitted(&item, sent, flags & 2 != 0),
                    };
                    out.push(answer(rop, index, value, &[]));
                }
                0x34 => {
                    let folder: [u8; 8] = asked.next(8)?.try_into().ok()?;
                    let message: [u8; 8] = asked.next(8)?.try_into().ok()?;
                    let there = self.items.iter().find(|i| short(&i.id) == message && short(&i.folder) == folder).map(|i| i.id.clone());
                    let value = match (refused(rop), object, there) {
                        (Some(v), ..) => v,
                        (None, Some(Object::Store), Some(item)) => self.called_off(&item),
                        (None, Some(Object::Store), None) => NOT_FOUND,
                        _ => NULL_OBJECT,
                    };
                    out.push(answer(rop, index, value, &[]));
                }
                0x01 => {
                    if let Some(o) = objects.0.get_mut(handle as usize) {
                        *o = Object::Gone;
                    }
                }
                _ => {
                    out.push(answer(rop, index, NOT_SUPPORTED, &[]));
                    break;
                }
            }
        }
        let lost = submits && super::super::super::server::take_one(&mut self.mapi.script.lost);
        Some((ids, (!lost).then(|| answered(&out, &handles))))
    }

    /// `RopAbortSubmit` on the message `item`: a draft again, if it was waiting to go.
    fn called_off(&mut self, item: &str) -> u32 {
        let Some(at) = self.deferred.held.iter().position(|(i, _)| i == item) else { return NOT_IN_QUEUE };
        self.deferred.held.remove(at);
        self.deferred.cancelled.push(item.to_string());
        self.mapi.aborted.push(item.to_string());
        if let Some(it) = self.items.iter_mut().find(|i| i.id == item) {
            it.draft = true;
        }
        0
    }

    /// `RopSubmitMessage` on the message `item`: held until the time it was given, or sent now.
    fn submitted(&mut self, item: &str, sent: bool, spooler: bool) -> u32 {
        let now = self.server_now();
        let given = if self.deferred.by_delivery_time { &self.deferred.delivery } else { &self.deferred.given };
        let at = given.iter().rev().find(|(i, _)| i == item).and_then(|(_, at)| quatrelle_jmap::utc_date(at));
        let Some(it) = self.items.iter_mut().find(|i| i.id == item) else { return NOT_FOUND };
        it.draft = false;
        self.mapi.submitted_raw.push((item.to_string(), it.raw.clone()));
        self.mapi.submitted.push((item.to_string(), sent));
        // Left to the spooler, its time isn't looked at.
        let at = at.filter(|_| !(spooler && self.grommunio.spooler_ignores_time)).unwrap_or(now);
        self.deferred.held.push((item.to_string(), at));
        self.release_due();
        0
    }
}
