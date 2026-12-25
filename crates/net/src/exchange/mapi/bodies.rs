// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MAPI over HTTP: the bodies of the three requests made ([MS-OXCMAPIHTTP] 2.2.4.1 `Connect`,
//! 2.2.4.2 `Execute`, 2.2.4.3 `Disconnect`), and the extended buffer the operations travel in
//! (`RPC_HEADER_EXT`, [MS-OXCRPC] 2.2.2.1).

use super::{Cut, Fail, Read};

/// `RPC_HEADER_EXT`'s flags.
const COMPRESSED: u16 = 0x0001;
const XOR_MAGIC: u16 = 0x0002;
const LAST: u16 = 0x0004;
/// `Execute`'s flags asking for an answer neither compressed nor masked ([MS-OXCRPC] 3.1.4.2:
/// `NoCompression`, `NoXorMagic`).
const PLAIN: u32 = 0x0000_0003;
/// The largest buffer of operations' answers taken: 32 KB and its header.
pub const MAX_ROP_OUT: u32 = 0x8008;
/// Largest auxiliary buffer passed over.
const MAX_AUX: usize = 64 << 10;
/// Longest text of `Connect`'s answer passed over, its end included.
const MAX_TEXT: usize = 1 << 10;

/// `Connect`'s request, for the user the X.500 name `dn` says: code page 1252, sorted and shown
/// as US English (nothing shown comes from there), no auxiliary buffer.
pub fn connect(dn: &str) -> Vec<u8> {
    let mut b = Vec::with_capacity(dn.len().saturating_add(21));
    b.extend_from_slice(dn.as_bytes());
    b.push(0);
    for n in [0u32, 1252, 0x0409, 0x0409, 0] {
        b.extend_from_slice(&n.to_le_bytes());
    }
    b
}

/// `Connect`'s answer: the session is open. What it says besides (how often to ask, names) is
/// passed over, within its bounds.
pub fn connected(body: &[u8]) -> Read<()> {
    let mut c = Cut::new(body);
    codes(&mut c)?;
    c.bytes(12).ok_or(Fail::Unreadable("Connect's answer"))?;
    // `DnPrefix` (ASCII), then `DisplayName` (UTF-16), each ended by a NUL.
    let end = c.rest().iter().take(MAX_TEXT).position(|b| *b == 0).ok_or(Fail::Unreadable("Connect's names"))?;
    c.bytes(end.saturating_add(1)).ok_or(Fail::Unreadable("Connect's names"))?;
    let end = c.rest().as_chunks::<2>().0.iter().take(MAX_TEXT / 2).position(|u| *u == [0, 0]).ok_or(Fail::Unreadable("Connect's names"))?;
    c.bytes(end.saturating_add(1).saturating_mul(2)).ok_or(Fail::Unreadable("Connect's names"))?;
    auxiliary(&mut c)
}

/// `Execute`'s request carrying `ops` (a list of operations and its handles, [`super::rops`]);
/// `None` when they're too long for one buffer.
pub fn execute(ops: &[u8]) -> Option<Vec<u8>> {
    let size = u16::try_from(ops.len()).ok()?;
    let mut b = Vec::with_capacity(ops.len().checked_add(24)?);
    b.extend_from_slice(&PLAIN.to_le_bytes());
    b.extend_from_slice(&u32::from(size).checked_add(8)?.to_le_bytes());
    for n in [0, LAST, size, size] {
        b.extend_from_slice(&n.to_le_bytes());
    }
    b.extend_from_slice(ops);
    b.extend_from_slice(&MAX_ROP_OUT.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    Some(b)
}

/// `Execute`'s answer: the operations' answers and their handles.
pub fn executed(body: &[u8]) -> Read<Vec<u8>> {
    let mut c = Cut::new(body);
    codes(&mut c)?;
    let sized = (|| {
        c.u32()?; // `Flags`, to be ignored.
        let size = c.u32().filter(|n| *n <= MAX_ROP_OUT)?;
        c.bytes(usize::try_from(size).ok()?)
    })();
    let ops = extended(sized.ok_or(Fail::Unreadable("Execute's answer"))?)?;
    auxiliary(&mut c)?;
    Ok(ops)
}

/// What an extended buffer holds: one block alone (`Last`), as long as it says, unmasked when it
/// came masked though asked not to; compressed, it's a refusal.
pub fn extended(buffer: &[u8]) -> Read<Vec<u8>> {
    const BAD: Fail = Fail::Unreadable("its extended buffer");
    let mut c = Cut::new(buffer);
    let (version, flags) = (c.u16().ok_or(BAD)?, c.u16().ok_or(BAD)?);
    let (size, actual) = (c.u16().ok_or(BAD)?, c.u16().ok_or(BAD)?);
    if flags & COMPRESSED != 0 {
        return Err(Fail::Unreadable("a compressed buffer"));
    }
    if version != 0 || flags & LAST == 0 || size != actual || c.rest().len() != usize::from(size) {
        return Err(BAD);
    }
    let mut held = c.rest().to_vec();
    if flags & XOR_MAGIC != 0 {
        mask(&mut held);
    }
    Ok(held)
}

/// Mask or unmask bytes ([MS-OXCRPC] 3.1.4.1.1.3): the same done twice gives them back.
pub fn mask(bytes: &mut [u8]) {
    bytes.iter_mut().for_each(|b| *b ^= 0xA5);
}

/// `Disconnect`'s request: no auxiliary buffer.
pub fn disconnect() -> Vec<u8> {
    vec![0; 4]
}

/// `Disconnect`'s answer.
pub fn disconnected(body: &[u8]) -> Read<()> {
    let mut c = Cut::new(body);
    codes(&mut c)?;
    auxiliary(&mut c)
}

/// The two codes every answer begins with, both 0 (a refusal has the first alone).
fn codes(c: &mut Cut<'_>) -> Read<()> {
    let bad = || Fail::Unreadable("its codes");
    match c.u32().ok_or_else(bad)? {
        0 => {}
        code => return Err(Fail::Status(code)),
    }
    match c.u32().ok_or_else(bad)? {
        0 => Ok(()),
        code => Err(Fail::Error(code)),
    }
}

/// The auxiliary buffer that ends every answer, passed over.
pub(super) fn auxiliary(c: &mut Cut<'_>) -> Read<()> {
    let size = c.u32().and_then(|n| usize::try_from(n).ok()).filter(|n| *n <= MAX_AUX);
    size.and_then(|n| c.bytes(n)).map(drop).ok_or(Fail::Unreadable("its auxiliary buffer"))
}
