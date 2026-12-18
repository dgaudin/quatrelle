// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The copy probe (Linux): what a copy of the process's memory would hold. A test reads its own
//! memory as a dump tool would, through `/proc/self/maps` and `/proc/self/mem` (plain file
//! reads), and looks for a marker of 32 random bytes: sealed, it isn't there; kept in clear (the
//! witness), it is.
//!
//! The probe never writes the marker in clear itself: it keeps `masked = marker ^ mask` and the
//! mask, and takes a byte `b` of memory for the marker's byte `j` when `b ^ mask[j] == masked[j]`.
//! The probes run one at a time, so no scan copies another probe's marker while it's in clear.
//!
//! The same probe looks for the key itself: in secret memory, it's in no copy.

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::keys::{KEY, KEYS, Keys, secret_page};
use crate::{KeyPlace, Sealed, Zeroizing};

/// Memory is read a megabyte at a time.
const CHUNK: usize = 1 << 20;
/// The scan stops after 2 GiB: a test process is far smaller.
const LIMIT: u64 = 2 << 30;
/// The probes' markers are 32 bytes long.
const MARKER: usize = 32;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A marker as the probe keeps it: masked.
struct Probe {
    mask: Vec<u8>,
    masked: Vec<u8>,
}

impl Probe {
    fn of(marker: &[u8]) -> Probe {
        let mut mask = vec![0; marker.len()];
        getrandom::fill(&mut mask).expect("the system's randomness");
        let masked = marker.iter().zip(&mask).map(|(m, k)| m ^ k).collect();
        Probe { mask, masked }
    }

    /// The probe for the key of `keys`, which it never copies in clear: it gives it masked.
    fn of_key(keys: &Keys) -> Probe {
        let mut mask = [0u8; KEY];
        getrandom::fill(&mut mask).expect("the system's randomness");
        let masked = keys.with_key_masked(&mask).expect("the keyring has a key");
        Probe { mask: mask.to_vec(), masked: masked.to_vec() }
    }

    /// Whether `bytes` are the marker.
    fn is(&self, bytes: &[u8]) -> bool {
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

    /// Whether the marker is in the process's readable memory (its first 2 GiB). A zone that
    /// can't be read, or stops being readable, is skipped.
    fn in_memory(&self) -> bool {
        let maps = std::fs::read_to_string("/proc/self/maps").expect("/proc/self/maps");
        let mem = File::open("/proc/self/mem").expect("/proc/self/mem");
        let overlap = self.mask.len().saturating_sub(1);
        let mut chunk = Zeroizing::new(vec![0u8; CHUNK]);
        let mut read = 0u64;
        for line in maps.lines() {
            let mut fields = line.split_whitespace();
            let (Some(range), Some(perms)) = (fields.next(), fields.next()) else { continue };
            let name = fields.nth(3).unwrap_or("");
            if !perms.starts_with('r') || name.starts_with("[vvar") || name == "[vsyscall]" {
                continue;
            }
            let Some((start, end)) = range.split_once('-') else { continue };
            let (Ok(mut at), Ok(end)) = (u64::from_str_radix(start, 16), u64::from_str_radix(end, 16)) else { continue };
            while at < end && read < LIMIT {
                let want = usize::try_from(end - at).unwrap_or(CHUNK).min(CHUNK);
                let n = match mem.read_at(&mut chunk[..want], at) {
                    Ok(0) | Err(_) => break,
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

fn random_marker() -> Zeroizing<Vec<u8>> {
    let mut marker = Zeroizing::new(vec![0u8; MARKER]);
    getrandom::fill(&mut marker).expect("the system's randomness");
    marker
}

#[test]
fn the_sealed_marker_isnt_in_memory() {
    let _one = one_at_a_time();
    let marker = random_marker();
    let probe = Probe::of(&marker);
    let sealed = Sealed::new(&marker);
    drop(marker);
    // Opening lends a copy in clear, wiped once the closure is done.
    assert!(sealed.open(|p| probe.is(p)), "the sealed marker doesn't open to itself");
    assert!(!probe.in_memory(), "the sealed marker is in the process's memory");
    drop(sealed);
}

#[test]
fn a_string_given_to_from_string_is_wiped() {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    // The marker comes after a prefix: freeing a block, the allocator writes over its first bytes
    // (glibc: 16), and would hide a marker left there unwiped.
    const PREFIX: &str = "the allocator's bookkeeping here";
    let _one = one_at_a_time();
    let raw = random_marker();
    // Exactly the room it needs: the string never grows, so no copy is left behind a reallocation.
    let mut text = String::with_capacity(PREFIX.len() + 2 * MARKER);
    text.push_str(PREFIX);
    for b in raw.iter() {
        text.push(char::from(HEX[usize::from(b >> 4)]));
        text.push(char::from(HEX[usize::from(b & 15)]));
    }
    drop(raw);
    let probe = Probe::of(&text.as_bytes()[PREFIX.len()..]);
    let sealed = Sealed::from_string(text);
    // Scanned before anything else is allocated: an opening's copy, as long, would take the
    // string's freed block and wipe it itself.
    assert!(!probe.in_memory(), "the string given to from_string is still in memory");
    assert_eq!(sealed.open_str(|s| s.strip_prefix(PREFIX).is_some_and(|hex| probe.is(hex.as_bytes()))), Some(true));
    drop(sealed);
}

#[test]
fn the_plain_marker_is_found() {
    let _one = one_at_a_time();
    let marker = random_marker();
    let probe = Probe::of(&marker);
    // The witness: a marker kept in clear, alive until the scan is done, is seen.
    assert!(probe.in_memory(), "the probe didn't find a marker kept in clear: it sees nothing");
    std::hint::black_box(&marker);
    drop(marker);
}

/// Runs `f` deep in the stack, below a frame of 64 KiB, as a worker deep in its calls would: what
/// `f` leaves in the stack stays there while the scan, from up here, uses only the top of it.
#[inline(never)]
fn deep<R>(f: impl FnOnce() -> R) -> R {
    let mut frame = [0u8; 64 << 10];
    std::hint::black_box(&mut frame);
    let r = f();
    std::hint::black_box(&mut frame);
    r
}

/// Seals and opens a secret with `keys`, deep in the stack: the cipher is made twice.
fn use_the_key(keys: &Keys) {
    deep(|| {
        let sealed = keys.seal(b"hunter2").expect("an open keyring seals");
        assert!(matches!(keys.try_open(&sealed), Ok(p) if p.as_slice() == b"hunter2"));
    });
}

#[test]
fn the_key_isnt_in_a_copy() {
    let _one = one_at_a_time();
    // The witness: a key on the heap is seen.
    let heap = Keys::on_the_heap();
    use_the_key(&heap);
    assert_eq!(heap.place(), KeyPlace::Heap);
    assert!(Probe::of_key(&heap).in_memory(), "the probe didn't find a key kept on the heap: it sees nothing");
    heap.close();
    // A key in secret memory isn't, nor the copies making a cipher leaves in the stack.
    let keys = Keys::new();
    use_the_key(&keys);
    match keys.place() {
        KeyPlace::SecretMemory => assert!(!Probe::of_key(&keys).in_memory(), "the key in secret memory is in a copy of the process's memory"),
        place => eprintln!("the key is in {place:?}, not in secret memory ({}): nothing to look for", why_no_secret_memory()),
    }
    keys.close();
}

#[test]
fn the_key_is_in_secret_memory_when_offered() {
    if crate::key_place() != KeyPlace::SecretMemory {
        eprintln!("the key isn't in secret memory: {}", why_no_secret_memory());
        return;
    }
    let at = KEYS.key_address().expect("a key in secret memory has an address");
    let maps = std::fs::read_to_string("/proc/self/maps").expect("/proc/self/maps");
    let line = maps
        .lines()
        .find(|line| {
            let range = line.split_whitespace().next().and_then(|r| r.split_once('-'));
            range
                .and_then(|(start, end)| Some((usize::from_str_radix(start, 16).ok()?, usize::from_str_radix(end, 16).ok()?)))
                .is_some_and(|(start, end)| (start..end).contains(&at))
        })
        .expect("the key's page is mapped");
    assert!(line.contains("secretmem"), "the key's page isn't secret memory: {line}");
    let mem = File::open("/proc/self/mem").expect("/proc/self/mem");
    let mut read = Zeroizing::new([0u8; KEY]);
    assert!(mem.read_at(&mut read[..], at as u64).is_err(), "the key's page can be read through /proc/self/mem");
}

/// Why the kernel gives no secret memory here, as it says.
fn why_no_secret_memory() -> String {
    match secret_page() {
        Ok(_) => "the kernel offers it, though".to_string(),
        Err(why) => why,
    }
}
