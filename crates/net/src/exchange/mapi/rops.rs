// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MAPI: the eight operations ("ROPs", [MS-OXCROPS] 2.2) a submission takes, and calling it off, each buffer of them
//! written whole and its answer read whole. A buffer is the list of operations, its length before
//! it (which counts itself), then the table of the handles they name by their place
//! ([MS-OXCROPS] 2.2.1).
//!
//! Four buffers, in this order: [`logon`], [`short_ids`], [`open`], [`submit`]; to call one off,
//! [`abort`] after the first two.

use super::ids::{LongTermId, server_id};
use super::{Cut, Fail, Read};

const RELEASE: u8 = 0x01;
const OPEN_MESSAGE: u8 = 0x03;
const SET_PROPERTIES: u8 = 0x0A;
const SAVE_CHANGES: u8 = 0x0C;
const SUBMIT_MESSAGE: u8 = 0x32;
const ABORT_SUBMIT: u8 = 0x34;
const ID_FROM_LONG_TERM_ID: u8 = 0x44;
const LOGON: u8 = 0xFE;

/// `ecNotInQueue`: the message isn't waiting to be sent ([MS-OXOMSG] 3.3.5.2).
const NOT_IN_QUEUE: u32 = 0x8004_0601;

/// A handle's place for one the server is to give.
const NO_HANDLE: u32 = 0xFFFF_FFFF;
/// `PidTagSentMailSvrEID`, a `PtypServerId`: the folder the message is filed in once sent
/// ([MS-OXOMSG] 2.2.3.10).
const SENT_MAIL: u32 = 0x6740_00FB;
/// Most property problems read in an answer (one property is set).
const MAX_PROBLEMS: u16 = 16;
/// The folders a logon lists, and the place of two of them ([MS-OXCSTOR] 2.2.1.1.3).
const FOLDERS: usize = 13;
const OUTBOX: usize = 5;
const SENT_ITEMS: usize = 6;

/// A folder's or a message's short id, as the server gave it.
pub type ShortId = [u8; 8];

/// A mailbox opened: its handle, its GUID and the two folders a submission needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mailbox {
    pub handle: u32,
    pub guid: [u8; 16],
    pub outbox: ShortId,
    pub sent: ShortId,
}

/// `ops` and the table of `handles` as one buffer.
fn buffer(ops: &[u8], handles: &[u32]) -> Option<Vec<u8>> {
    let size = u16::try_from(ops.len()).ok()?.checked_add(2)?;
    let mut b = Vec::with_capacity(usize::from(size).checked_add(handles.len().checked_mul(4)?)?);
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(ops);
    handles.iter().for_each(|h| b.extend_from_slice(&h.to_le_bytes()));
    Some(b)
}

/// A buffer's answers, and its handles: as many as were asked with (`asked`), each operation
/// here naming the last of them ([MS-OXCROPS] 3.2.5.2).
fn answers(held: &[u8], asked: usize) -> Read<(Cut<'_>, Vec<u32>)> {
    let bad = || Fail::Unreadable("its list of operations");
    let mut c = Cut::new(held);
    let size = c.u16().and_then(|n| usize::from(n).checked_sub(2)).ok_or_else(bad)?;
    let ops = c.bytes(size).ok_or_else(bad)?;
    let table = c.rest();
    if Some(table.len()) != asked.checked_mul(4) {
        return Err(Fail::Unreadable("its table of handles"));
    }
    let handles = table.as_chunks::<4>().0.iter().copied().map(u32::from_le_bytes).collect();
    Ok((Cut::new(ops), handles))
}

/// The answer of the operation `rop` on the handle's place `index` begins here: done, or the
/// refusal it says. Another operation's (`RopBackoff` and `RopBufferTooSmall` among them) isn't
/// passed over.
fn done(c: &mut Cut<'_>, rop: u8, index: u8) -> Read<()> {
    let bad = || Fail::Unreadable("an answer to another operation");
    if c.u8().ok_or_else(bad)? != rop || c.u8().ok_or_else(bad)? != index {
        return Err(bad());
    }
    match c.u32().ok_or_else(bad)? {
        0 => Ok(()),
        value => Err(Fail::Rop { rop, value }),
    }
}

/// Nothing follows the last answer.
fn ended(c: &Cut<'_>) -> Read<()> {
    if c.rest().is_empty() { Ok(()) } else { Err(Fail::Unreadable("more answers than operations")) }
}

/// `RopLogon` ([MS-OXCROPS] 2.2.3.1, [MS-OXCSTOR] 2.2.1.1): open the private mailbox the X.500
/// name `dn` says.
pub fn logon(dn: &str) -> Option<Vec<u8>> {
    let mut ops = vec![LOGON, 0, 0, 0x01];
    // `USE_PER_MDB_REPLID_MAPPING`, then `StoreState`.
    ops.extend_from_slice(&0x0100_0000u32.to_le_bytes());
    ops.extend_from_slice(&0u32.to_le_bytes());
    ops.extend_from_slice(&u16::try_from(dn.len()).ok()?.checked_add(1)?.to_le_bytes());
    ops.extend_from_slice(dn.as_bytes());
    ops.push(0);
    buffer(&ops, &[NO_HANDLE])
}

/// [`logon`]'s answer. A redirection to another server (`ecWrongServer`) isn't followed.
pub fn logged_on(held: &[u8]) -> Read<Mailbox> {
    let (mut c, handles) = answers(held, 1)?;
    done(&mut c, LOGON, 0)?;
    let read = (|| {
        // `LogonFlags`: a private mailbox, as asked.
        c.u8().filter(|flags| flags & 0x01 != 0)?;
        let mut folders = [ShortId::default(); FOLDERS];
        for f in &mut folders {
            *f = c.array()?;
        }
        c.u8()?;
        let guid = c.array()?;
        // `ReplId`, `ReplGuid`, `LogonTime`, `GwartTime`, `StoreState`.
        c.bytes(2 + 16 + 8 + 8 + 4)?;
        Some(Mailbox { handle: *handles.first()?, guid, outbox: *folders.get(OUTBOX)?, sent: *folders.get(SENT_ITEMS)? })
    })();
    ended(&c)?;
    read.filter(|m| m.handle != NO_HANDLE).ok_or(Fail::Unreadable("the mailbox it opened"))
}

/// `RopIdFromLongTermId` twice ([MS-OXCROPS] 2.2.3.9): the short ids of a folder and a message.
pub fn short_ids(mailbox: &Mailbox, folder: &LongTermId, message: &LongTermId) -> Option<Vec<u8>> {
    let mut ops = Vec::with_capacity(54);
    for id in [folder, message] {
        ops.extend_from_slice(&[ID_FROM_LONG_TERM_ID, 0, 0]);
        ops.extend_from_slice(id);
    }
    buffer(&ops, &[mailbox.handle])
}

/// [`short_ids`]'s answer: the folder's, then the message's.
pub fn short_ids_read(held: &[u8]) -> Read<(ShortId, ShortId)> {
    let (mut c, _) = answers(held, 1)?;
    let mut next = || -> Read<ShortId> {
        done(&mut c, ID_FROM_LONG_TERM_ID, 0)?;
        c.array().ok_or(Fail::Unreadable("an id"))
    };
    let ids = (next()?, next()?);
    ended(&c)?;
    Ok(ids)
}

/// `RopOpenMessage` ([MS-OXCROPS] 2.2.6.1), to change it. Alone in its buffer: its answer says
/// the subject and the recipients, which nothing here reads.
pub fn open(mailbox: &Mailbox, folder: ShortId, message: ShortId) -> Option<Vec<u8>> {
    let mut ops = vec![OPEN_MESSAGE, 0, 0, 1];
    // The session's own code page.
    ops.extend_from_slice(&0x0FFFu16.to_le_bytes());
    ops.extend_from_slice(&folder);
    ops.push(0x01);
    ops.extend_from_slice(&message);
    buffer(&ops, &[mailbox.handle, NO_HANDLE])
}

/// [`open`]'s answer: the message's handle.
pub fn opened(held: &[u8]) -> Read<u32> {
    let (mut c, handles) = answers(held, 2)?;
    done(&mut c, OPEN_MESSAGE, 1)?;
    handles.get(1).copied().filter(|h| *h != NO_HANDLE).ok_or(Fail::Unreadable("the message it opened"))
}

/// The submission, in one buffer: the folder it's filed in once sent (`RopSetProperties`,
/// [MS-OXCROPS] 2.2.8.6), saved (`RopSaveChangesMessage`, 2.2.6.3), submitted
/// (`RopSubmitMessage`, 2.2.7.1, no flag: the server holds it until its time), let go of
/// (`RopRelease`, 2.2.15.3).
pub fn submit(mailbox: &Mailbox, message: u32) -> Option<Vec<u8>> {
    let id = server_id(mailbox.sent);
    let mut ops = vec![SET_PROPERTIES, 0, 1];
    // The values' length: their number, a tag, a length and the id.
    ops.extend_from_slice(&u16::try_from(id.len()).ok()?.checked_add(2 + 4 + 2)?.to_le_bytes());
    ops.extend_from_slice(&1u16.to_le_bytes());
    ops.extend_from_slice(&SENT_MAIL.to_le_bytes());
    ops.extend_from_slice(&u16::try_from(id.len()).ok()?.to_le_bytes());
    ops.extend_from_slice(&id);
    // `KeepOpenReadWrite`.
    ops.extend_from_slice(&[SAVE_CHANGES, 0, 1, 1, 0x02]);
    ops.extend_from_slice(&[SUBMIT_MESSAGE, 0, 1, 0]);
    ops.extend_from_slice(&[RELEASE, 0, 1]);
    buffer(&ops, &[mailbox.handle, message])
}

/// `RopAbortSubmit` ([MS-OXCROPS] 2.2.7.2): the message submitted isn't to be sent.
pub fn abort(mailbox: &Mailbox, folder: ShortId, message: ShortId) -> Option<Vec<u8>> {
    let mut ops = vec![ABORT_SUBMIT, 0, 0];
    ops.extend_from_slice(&folder);
    ops.extend_from_slice(&message);
    buffer(&ops, &[mailbox.handle])
}

/// [`abort`]'s answer: the message won't be sent, called off or not waiting to be.
pub fn aborted(held: &[u8]) -> Read<()> {
    let (mut c, _) = answers(held, 1)?;
    let said = done(&mut c, ABORT_SUBMIT, 0);
    ended(&c)?;
    match said {
        Err(Fail::Rop { value: NOT_IN_QUEUE, .. }) => Ok(()),
        said => said,
    }
}

/// What the server made of a submission.
#[derive(Debug)]
pub enum Submitted {
    /// Taken: the message is the server's to send.
    Taken,
    /// Refused, in so many words: it wasn't submitted.
    Refused(Fail),
    /// The answer doesn't tell: one that can't be read whole, or one that says both that it was
    /// submitted and that something before failed. Only the message on the server does.
    Unclear(Fail),
}

/// [`submit`]'s answer. The operations after one that failed are carried out all the same
/// ([MS-OXCROPS] 3.2.5.1), so what `RopSubmitMessage` returned alone says whether it went.
pub fn submitted(held: &[u8]) -> Submitted {
    let (mut c, _) = match answers(held, 2) {
        Ok(read) => read,
        Err(e) => return Submitted::Unclear(e),
    };
    // The first that failed before the submission.
    let set = done(&mut c, SET_PROPERTIES, 1).and_then(|()| problems(&mut c));
    let mut before = match set {
        Ok(problem) => problem,
        Err(e @ Fail::Rop { .. }) => Some(e),
        Err(e) => return Submitted::Unclear(e),
    };
    match done(&mut c, SAVE_CHANGES, 1) {
        // `InputHandleIndex`, then the message's id.
        Ok(()) if c.bytes(9).and_then(|b| b.first()) == Some(&1) => {}
        Ok(()) => return Submitted::Unclear(Fail::Unreadable("the message it saved")),
        Err(e @ Fail::Rop { .. }) => {
            before.get_or_insert(e);
        }
        Err(e) => return Submitted::Unclear(e),
    }
    let submitted = done(&mut c, SUBMIT_MESSAGE, 1);
    if let Err(e) = ended(&c) {
        return Submitted::Unclear(e);
    }
    match (submitted, before) {
        (Ok(()), None) => Submitted::Taken,
        (Ok(()), Some(e)) => Submitted::Unclear(e),
        (Err(e @ Fail::Rop { .. }), before) => Submitted::Refused(before.unwrap_or(e)),
        (Err(e), _) => Submitted::Unclear(e),
    }
}

/// The property problems of a `RopSetProperties` answer: the first one, as a refusal.
fn problems(c: &mut Cut<'_>) -> Read<Option<Fail>> {
    let bad = || Fail::Unreadable("its property problems");
    let count = c.u16().filter(|n| *n <= MAX_PROBLEMS).ok_or_else(bad)?;
    let mut first = None;
    for _ in 0..count {
        // `Index`, `PropertyTag`, `ErrorCode`.
        c.bytes(6).ok_or_else(bad)?;
        let value = c.u32().ok_or_else(bad)?;
        first.get_or_insert(Fail::Rop { rop: SET_PROPERTIES, value });
    }
    Ok(first)
}
