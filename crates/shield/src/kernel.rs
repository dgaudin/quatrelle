// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sealing by the kernel (Windows). `CryptProtectMemory` with `CRYPTPROTECTMEMORY_SAME_PROCESS`
//! encrypts a buffer in place under a key the kernel keeps for this process: a copy of the
//! process's memory doesn't hold it, and no other process can decrypt what it sealed. The buffer
//! is a whole number of 16-byte blocks, so a secret is padded with zeros and its length kept
//! beside it.

use windows_sys::Win32::Security::Cryptography::{
    CRYPTPROTECTMEMORY_BLOCK_SIZE, CRYPTPROTECTMEMORY_SAME_PROCESS, CryptProtectMemory, CryptUnprotectMemory,
};
use zeroize::Zeroizing;

use crate::sealed::Inner;

/// The kernel encrypts whole blocks of 16 bytes.
const BLOCK: usize = CRYPTPROTECTMEMORY_BLOCK_SIZE as usize;
/// `ERROR_INVALID_PARAMETER`: what the kernel would say itself of a length it can't take.
const INVALID: u32 = 87;

/// Encrypts `buf` in place. Its length is a whole number of blocks; the error is Windows'.
pub(crate) fn protect(buf: &mut [u8]) -> Result<(), u32> {
    let len = whole_blocks(buf)?;
    // SAFETY: `buf` is a live buffer of exactly `len` bytes, borrowed exclusively, which the call
    // rewrites in place and doesn't keep.
    let done = unsafe { CryptProtectMemory(buf.as_mut_ptr().cast(), len, CRYPTPROTECTMEMORY_SAME_PROCESS) };
    if done == 0 { Err(last_error()) } else { Ok(()) }
}

/// Decrypts in place what [`protect`] encrypted.
pub(crate) fn unprotect(buf: &mut [u8]) -> Result<(), u32> {
    let len = whole_blocks(buf)?;
    // SAFETY: `buf` is a live buffer of exactly `len` bytes, borrowed exclusively, which the call
    // rewrites in place and doesn't keep.
    let done = unsafe { CryptUnprotectMemory(buf.as_mut_ptr().cast(), len, CRYPTPROTECTMEMORY_SAME_PROCESS) };
    if done == 0 { Err(last_error()) } else { Ok(()) }
}

/// `buf`'s length for the kernel: a whole number of blocks, one at least, below 4 GiB.
fn whole_blocks(buf: &[u8]) -> Result<u32, u32> {
    if buf.is_empty() || !buf.len().is_multiple_of(BLOCK) {
        return Err(INVALID);
    }
    u32::try_from(buf.len()).map_err(|_| INVALID)
}

/// The calling thread's last Windows error.
pub(crate) fn last_error() -> u32 {
    std::io::Error::last_os_error().raw_os_error().map_or(0, |e| u32::from_ne_bytes(e.to_ne_bytes()))
}

/// `plain` sealed by the kernel: a copy padded with zeros to a whole number of blocks (one for an
/// empty secret), encrypted in place. On an error, the copy is wiped.
pub(crate) fn seal(plain: &[u8]) -> Result<Inner, u32> {
    let padded = plain.len().div_ceil(BLOCK).max(1).checked_mul(BLOCK).ok_or(INVALID)?;
    let mut data = Zeroizing::new(vec![0u8; padded]);
    data.get_mut(..plain.len()).ok_or(INVALID)?.copy_from_slice(plain);
    protect(&mut data)?;
    Ok(Inner::Kernel { data, len: plain.len() })
}

/// A copy of the secret `data` seals, decrypted in the copy (never in place, so openings at the
/// same time stay right) and cut to its `len`. Wiped when dropped, padding and all.
pub(crate) fn open(data: &[u8], len: usize) -> Result<Zeroizing<Vec<u8>>, u32> {
    let mut plain = Zeroizing::new(data.to_vec());
    unprotect(&mut plain)?;
    plain.truncate(len);
    Ok(plain)
}
