// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MAPI: the identifiers of a folder and a message, from what EWS says of the message to what the
//! operations name it by ([MS-OXCDATA] 2.2).

use super::Cut;

/// The length of a message's EntryID ([MS-OXCDATA] 2.2.4.2).
pub const ENTRY_ID: usize = 70;
/// A LongTermID ([MS-OXCDATA] 2.2.1.3.1): a database's GUID, a counter in it, two bytes of nothing.
pub type LongTermId = [u8; 24];
/// The type of a message in a private mailbox (`eitLTPrivateMessage`).
const PRIVATE_MESSAGE: u16 = 0x0007;

/// What a message's EntryID (`PidTagEntryId`, as EWS gives it) says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryId {
    /// The mailbox it's in (`MailboxGuid`, as the logon says it).
    pub mailbox: [u8; 16],
    pub folder: LongTermId,
    pub message: LongTermId,
}

impl EntryId {
    /// Read, whole and exact: a long-term EntryID of a message in a private mailbox.
    pub fn read(bytes: &[u8]) -> Option<EntryId> {
        if bytes.len() != ENTRY_ID {
            return None;
        }
        let mut c = Cut::new(bytes);
        c.u32().filter(|flags| *flags == 0)?;
        let mailbox = c.array()?;
        c.u16().filter(|kind| *kind == PRIVATE_MESSAGE)?;
        Some(EntryId { mailbox, folder: c.array()?, message: c.array()? })
    }
}

/// The value of a `PtypServerId` property naming the folder `fid` of this mailbox ([MS-OXCDATA]
/// 2.11.1.4): `Ours`, the folder's id, no message, no instance.
pub fn server_id(fid: [u8; 8]) -> [u8; 21] {
    let mut id = [0u8; 21];
    let named = std::iter::once(1u8).chain(fid);
    id.iter_mut().zip(named).for_each(|(slot, b)| *slot = b);
    id
}
