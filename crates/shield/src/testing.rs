// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What other crates' tests need to check the seal (feature `test-support`; always built for the
//! shield's own tests): the copy probe, which reads the process's memory as a dump tool would, and
//! a seal that can't be opened.
#![allow(clippy::expect_used)]

#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::os::unix::fs::FileExt;

use crate::sealed::Inner;
use crate::{Sealed, Zeroizing};

/// Memory is read a megabyte at a time.
#[cfg(unix)]
const CHUNK: usize = 1 << 20;
/// The scan reads 16 GiB at most (past it, the probe panics rather than say a marker is absent).
/// The network crate's test process, its fake servers running, has close to 4 GiB readable: a
/// scan that stopped at 2 GiB missed what lay past it.
#[cfg(unix)]
const LIMIT: u64 = 16 << 30;
/// What a zone that can't be read is passed over by before the next try: a page.
#[cfg(unix)]
const PAGE: u64 = 4096;

/// A marker as the probe keeps it: masked.
#[cfg(unix)]
pub struct Probe {
    pub(crate) mask: Vec<u8>,
    pub(crate) masked: Vec<u8>,
}

#[cfg(unix)]
impl Probe {
    /// The probe for `marker`, which it never keeps in clear.
    pub fn of(marker: &[u8]) -> Probe {
        let mut mask = vec![0; marker.len()];
        getrandom::fill(&mut mask).expect("the system's randomness");
        let masked = marker.iter().zip(&mask).map(|(m, k)| m ^ k).collect();
        Probe { mask, masked }
    }

    /// Whether `bytes` are the marker.
    pub fn is(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.mask.len() && bytes.iter().zip(&self.mask).zip(&self.masked).all(|((b, k), m)| b ^ k == *m)
    }

    /// Whether the marker is somewhere in `zone`.
    fn in_zone(&self, zone: &[u8]) -> bool {
        let len = self.mask.len();
        if len == 0 || zone.len() < len {
            return false;
        }
        let (k0, m0) = (self.mask[0], self.masked[0]);
        (0..=zone.len() - len).any(|i| zone[i] ^ k0 == m0 && self.is(&zone[i..i + len]))
    }

    /// Whether the marker is in the process's readable memory (its first 16 GiB). The zones
    /// that can be written are read first: the copies a test looks for are made while it runs,
    /// so a marker is found without reading the rest. A page that can't be read (a zone let go
    /// meanwhile by another thread) is passed over, not the rest of its zone.
    pub fn in_memory(&self) -> bool {
        self.in_memory_within(LIMIT)
    }

    /// [`Probe::in_memory`], reading `limit` bytes at most. Stopped there with memory left
    /// unread, it can't tell the marker isn't there: it panics, never answering that it's absent
    /// from what it didn't read. A marker found first, or memory read whole, is its answer.
    pub(crate) fn in_memory_within(&self, limit: u64) -> bool {
        let maps = std::fs::read_to_string("/proc/self/maps").expect("/proc/self/maps");
        let mem = File::open("/proc/self/mem").expect("/proc/self/mem");
        let overlap = self.mask.len().saturating_sub(1);
        let mut chunk = Zeroizing::new(vec![0u8; CHUNK]);
        let mut read = 0u64;
        let mut zones: Vec<(bool, u64, u64)> = Vec::new();
        for line in maps.lines() {
            let mut fields = line.split_whitespace();
            let (Some(range), Some(perms)) = (fields.next(), fields.next()) else { continue };
            let name = fields.nth(3).unwrap_or("");
            if !perms.starts_with('r') || name.starts_with("[vvar") || name == "[vsyscall]" {
                continue;
            }
            let Some((start, end)) = range.split_once('-') else { continue };
            let (Ok(start), Ok(end)) = (u64::from_str_radix(start, 16), u64::from_str_radix(end, 16)) else { continue };
            zones.push((!perms.starts_with("rw"), start, end));
        }
        // The writable zones first (`false` sorts before `true`), each kind in address order.
        zones.sort_unstable();
        for (_, mut at, end) in zones {
            while at < end {
                assert!(
                    read < limit,
                    "the memory probe stopped at its limit of {limit} bytes with memory left unread: it can't tell the marker isn't there"
                );
                let want = usize::try_from(end - at).unwrap_or(CHUNK).min(CHUNK);
                let n = match mem.read_at(&mut chunk[..want], at) {
                    Ok(0) => break,
                    Err(_) => {
                        // Counted as read: a zone that fails page after page still ends the scan.
                        at = at.saturating_add(PAGE) & !(PAGE - 1);
                        read += PAGE;
                        continue;
                    }
                    Ok(n) => n,
                };
                if self.in_zone(&chunk[..n]) {
                    return true;
                }
                read += n as u64;
                // The next read starts a little before this one ended: a marker across the two is seen.
                let step = if at + (n as u64) < end { n.saturating_sub(overlap).max(1) } else { n };
                at += step as u64;
            }
        }
        false
    }
}

impl Sealed {
    /// A seal of `len` bytes that can't be opened (sealed under another key, or damaged): it opens
    /// to an empty copy, as the real one would. A `len` of 0 is taken as 1.
    pub fn damaged(len: usize) -> Sealed {
        Sealed { inner: Inner::Aes { nonce: [0; 12], tag: [0; 16], data: Zeroizing::new(vec![1; len.max(1)]) } }
    }
}
