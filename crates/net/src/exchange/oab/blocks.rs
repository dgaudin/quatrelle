// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The offline address book's compressed file ([MS-OXOAB] 2.11): a header, then blocks of at most
//! 256 KB, each compressed on its own with LZX ([MS-PATCH]; the `lzxd` crate) or left as it is,
//! with a checksum of what it unpacks to. Unpacked a block at a time, as it's read: neither the
//! whole nor what the header says is ever allocated.

use std::panic::{AssertUnwindSafe, catch_unwind};

use lzxd::{Lzxd, WindowSize};

use super::MAX_UNPACKED;
use crate::exchange::mapi::Cut;

/// The largest block taken (Exchange's are 256 KB).
const MAX_BLOCK: usize = 4 << 20;
/// What LZX unpacks at once.
const CHUNK: usize = 32 << 10;

/// The unpacked file, read from the front.
pub struct Blocks<'a> {
    rest: Cut<'a>,
    /// The largest block, as the header says.
    most: usize,
    /// What's left to unpack, as the header says.
    left: u64,
    /// What's unpacked and not read yet, from `at`.
    open: Vec<u8>,
    at: usize,
}

impl<'a> Blocks<'a> {
    pub fn new(file: &'a [u8]) -> Result<Blocks<'a>, &'static str> {
        const BAD: &str = "not a compressed address book";
        let mut c = Cut::new(file);
        // `ulVersionHi`, `ulVersionLo`: 3, 1 for a full file.
        if (c.u32(), c.u32()) != (Some(3), Some(1)) {
            return Err(BAD);
        }
        let most = c.u32().and_then(|n| usize::try_from(n).ok()).filter(|n| (1..=MAX_BLOCK).contains(n)).ok_or(BAD)?;
        let left = c.u32().map(u64::from).filter(|n| *n <= MAX_UNPACKED).ok_or(BAD)?;
        Ok(Blocks { rest: c, most, left, open: Vec::new(), at: 0 })
    }

    /// The next `n` bytes, `max` asked at most.
    pub(super) fn bytes(&mut self, n: usize) -> Result<&[u8], &'static str> {
        while self.open.len().saturating_sub(self.at) < n {
            self.unpack()?;
        }
        let from = self.at;
        self.at = self.at.saturating_add(n);
        self.open.get(from..self.at).ok_or("cut short")
    }

    pub(super) fn u32(&mut self) -> Result<u32, &'static str> {
        self.bytes(4)?.try_into().map(u32::from_le_bytes).map_err(|_| "cut short")
    }

    /// Whether all of it was read, nothing left over.
    pub(super) fn is_over(&self) -> bool {
        self.left == 0 && self.at == self.open.len() && self.rest.rest().is_empty()
    }

    /// The next block (`LZX_BLK`), put after what isn't read yet.
    fn unpack(&mut self) -> Result<(), &'static str> {
        const CUT: &str = "a block cut short";
        if self.left == 0 {
            return Err("cut short");
        }
        let c = &mut self.rest;
        let compressed = match c.u32().ok_or(CUT)? {
            0 => false,
            1 => true,
            _ => return Err("a block of another kind"),
        };
        let packed = c.u32().and_then(|n| usize::try_from(n).ok()).ok_or(CUT)?;
        let size = c.u32().and_then(|n| usize::try_from(n).ok()).ok_or(CUT)?;
        let crc = c.u32().ok_or(CUT)?;
        // Every block unpacks to something: one that didn't would come again and again.
        if size == 0 || size > self.most || u64::try_from(size).unwrap_or(u64::MAX) > self.left {
            return Err("a block larger than the file says");
        }
        let data = c.bytes(packed).ok_or(CUT)?;
        self.left = self.left.saturating_sub(u64::try_from(size).unwrap_or(u64::MAX));
        self.open.drain(..self.at.min(self.open.len()));
        self.at = 0;
        if !compressed {
            if data.len() != size || !checks(crc, data) {
                return Err("a damaged block");
            }
            self.open.extend_from_slice(data);
            return Ok(());
        }
        // The window is as large as what's compressed ([MS-PATCH] 2.2: the smallest power of two
        // from 128 KB that holds it); the last block, shorter, may have kept the others'.
        for of in [size, self.most] {
            if let Some(out) = lzx(data, size, of).filter(|out| checks(crc, out)) {
                self.open.extend_from_slice(&out);
                return Ok(());
            }
        }
        Err("a damaged block")
    }
}

/// The checksum the specification describes: CRC-32 from 0xFFFFFFFF without its last inversion
/// (its own example, 3.3, is computed so); as it usually is, inverted, is right too.
fn checks(crc: u32, data: &[u8]) -> bool {
    let sum = crc32fast::hash(data);
    crc == sum || crc == !sum
}

/// `data` unpacked to `size` bytes, compressed with the window for `of` bytes. `None` when it
/// isn't that: the crate's asserts are caught here, with whatever else is wrong.
fn lzx(data: &[u8], size: usize, of: usize) -> Option<Vec<u8>> {
    let window = match of.next_power_of_two() {
        n if n <= 0x2_0000 => WindowSize::KB128,
        0x4_0000 => WindowSize::KB256,
        0x8_0000 => WindowSize::KB512,
        0x10_0000 => WindowSize::MB1,
        0x20_0000 => WindowSize::MB2,
        _ => WindowSize::MB4,
    };
    catch_unwind(AssertUnwindSafe(|| {
        let mut state = Lzxd::new(window);
        let mut c = Cut::new(data);
        let mut out = Vec::with_capacity(size);
        while out.len() < size {
            // Each 32 KB of what it unpacks to comes after its length packed.
            let packed = usize::from(c.u16()?);
            let chunk = c.bytes(packed)?;
            let wanted = size.saturating_sub(out.len()).min(CHUNK);
            out.extend_from_slice(state.decompress_next(chunk, wanted).ok()?);
        }
        (out.len() == size && c.rest().is_empty()).then_some(out)
    }))
    .ok()
    .flatten()
}
