// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The shield's tests: what a seal keeps, what it shows, where its key is, and a keyring closed
//! at exit.

use crate::keys::{Closed, KeyStore, Keys, make_key};
use crate::{KeyPlace, Measure, Report, Sealed};

#[cfg(target_os = "linux")]
mod copy_probe;
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "macos", windows))]
mod process_probe;
#[cfg(all(feature = "wayland", any(target_os = "linux", target_os = "freebsd")))]
mod wayland_export;

/// The secrets the round trips seal: empty, around one AES block, a megabyte, text and any byte.
fn secrets() -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = [0usize, 1, 15, 16, 17, 1 << 20].iter().map(|&n| (0..n).map(|i| (i.wrapping_mul(7) + 3) as u8).collect()).collect();
    all.push("pässwörd✓".as_bytes().to_vec());
    all.push((0..=255u8).collect());
    all
}

#[test]
fn round_trips() {
    for plain in secrets() {
        let sealed = Sealed::new(&plain);
        assert_eq!(sealed.len(), plain.len());
        assert_eq!(sealed.is_empty(), plain.is_empty());
        assert!(sealed.open(|p| p == plain.as_slice()), "{} bytes didn't come back", plain.len());
    }
    let text = Sealed::from_string("pässwörd✓".to_string());
    assert_eq!(text.open_str(|s| s == "pässwörd✓"), Some(true));
    assert_eq!(text.len(), "pässwörd✓".len());
}

#[test]
fn open_str_refuses_what_isnt_utf8() {
    assert_eq!(Sealed::new(&[0xff, 0xfe]).open_str(|s| s.len()), None);
    assert_eq!(Sealed::new(b"").open_str(|s| s.len()), Some(0));
    assert_eq!(Sealed::default().open_str(|s| s.len()), Some(0));
}

#[test]
fn sealed_isnt_plain() {
    let secret = b"correct horse battery staple";
    let sealed = Sealed::new(secret);
    let raw = sealed.raw();
    assert!(raw.len() >= secret.len(), "the seal keeps the whole secret, encrypted");
    assert!(!raw.windows(secret.len()).any(|w| w == secret), "the secret is in the seal in clear");
    // Not even a part of it: no 4 bytes in a row.
    assert!(!secret.windows(4).any(|part| raw.windows(4).any(|w| w == part)));
}

#[test]
fn debug_hides() {
    assert_eq!(format!("{:?}", Sealed::new(b"hunter2")), "Sealed(7 bytes)");
    assert_eq!(format!("{:?}", Sealed::default()), "Sealed(0 bytes)");
    assert_eq!(format!("{:#?}", Sealed::from_string("hunter2".to_string())), "Sealed(7 bytes)");
}

#[test]
fn clone_reseals() {
    let a = Sealed::new(b"hunter2");
    let b = a.clone();
    assert!(b.open(|p| p == b"hunter2"));
    if cfg!(windows) {
        // The kernel seals, without a nonce.
        assert!(a.nonce().is_none() && b.nonce().is_none());
    } else {
        assert!(a.nonce().is_some());
        assert_ne!(a.nonce(), b.nonce(), "a clone is sealed again, under a new nonce");
        assert_ne!(a.raw(), b.raw());
    }
    assert_eq!(Sealed::default().clone(), Sealed::default());
}

#[test]
fn equality_opens_both() {
    let a = Sealed::new(b"hunter2");
    assert_eq!(a, Sealed::new(b"hunter2"));
    assert_ne!(a, Sealed::new(b"hunter3"));
    assert_ne!(a, Sealed::new(b"hunter"));
    assert_eq!(Sealed::default(), Sealed::new(b""));
    assert_ne!(Sealed::default(), a);
}

#[test]
fn concurrent_opens_read_back_their_own_secret() {
    let threads: Vec<_> = (0..8u32)
        .map(|t| {
            std::thread::spawn(move || {
                for round in 0..500u32 {
                    let secret = format!("thread {t}, round {round}: {}", "x".repeat((round % 40) as usize));
                    let sealed = Sealed::new(secret.as_bytes());
                    assert!(sealed.open(|p| p == secret.as_bytes()), "thread {t} round {round} read another secret");
                }
            })
        })
        .collect();
    for t in threads {
        t.join().expect("a sealing thread panicked");
    }
}

#[test]
fn a_closed_keyring_never_opens_to_an_empty_secret() {
    for keys in [Keys::new(), Keys::on_the_heap()] {
        let sealed = keys.seal(b"hunter2").expect("an open keyring seals");
        assert!(matches!(keys.try_open(&sealed), Ok(p) if p.as_slice() == b"hunter2"));
        let place = keys.place();
        assert_ne!(place, KeyPlace::Unsealed);
        keys.close();
        assert!(matches!(keys.try_open(&sealed), Err(Closed)), "a closed keyring opened a secret");
        assert!(matches!(keys.seal(b"hunter2"), Err(Closed)), "a closed keyring sealed a secret");
        // An empty secret needs no key: it's still empty, never mistaken for a wiped one.
        assert!(matches!(keys.try_open(&Sealed::default()), Ok(p) if p.is_empty()));
        assert_eq!(keys.place(), place, "the place the key was in");
        // Wiped again (an exit after the app's own): nothing changes.
        keys.close();
        assert!(matches!(keys.try_open(&sealed), Err(Closed)) && matches!(keys.seal(b"hunter2"), Err(Closed)));
        assert_eq!(keys.place(), place, "the place the key was in, still");
    }
}

#[test]
fn an_unreadable_seal_opens_to_nothing_and_open_str_says_so() {
    // Sealed under another key: the process's key can't open it (C7). With AES: under Windows
    // the kernel's key is the same for the whole process.
    let other = Keys::on_the_heap();
    let sealed = other.seal(b"hunter2").expect("an open keyring seals");
    assert_eq!(sealed.len(), 7);
    assert!(sealed.open(<[u8]>::is_empty), "an unreadable seal lends nothing");
    assert_eq!(sealed.open_str(|s| s.len()), None, "open_str says it couldn't open");
    assert_ne!(sealed, sealed.clone(), "two unreadable seals aren't equal");
    assert_eq!(sealed.clone().raw(), sealed.raw(), "a clone keeps what it can't open as it is");
}

#[test]
fn without_randomness_secrets_stay_plain_but_work() {
    let keys = Keys::without_randomness();
    let sealed = keys.seal(b"hunter2").expect("a keyring without a key still keeps secrets");
    assert!(sealed.nonce().is_none(), "no key: not encrypted");
    assert!(matches!(keys.try_open(&sealed), Ok(p) if p.as_slice() == b"hunter2"));
    assert_eq!(keys.place(), KeyPlace::Unsealed);
}

#[test]
fn the_key_is_where_the_system_keeps_it() {
    let place = crate::key_place();
    if cfg!(windows) {
        assert_eq!(place, KeyPlace::Kernel);
    } else if cfg!(target_os = "linux") {
        assert!(matches!(place, KeyPlace::SecretMemory | KeyPlace::Heap), "{place:?}");
    } else {
        assert_eq!(place, KeyPlace::Heap);
    }
}

#[test]
fn no_secret_memory_falls_back_to_the_heap() {
    let store = make_key(|| Err("ENOSYS".into()));
    assert!(matches!(store, KeyStore::Heap(_)));
    assert_eq!(store.place(), KeyPlace::Heap);
    // A keyring without secret memory (and, under Windows, one the kernel refused to seal for)
    // seals with AES, its key on the heap.
    let keys = Keys::on_the_heap();
    let sealed = keys.seal(b"hunter2").expect("an open keyring seals");
    assert!(sealed.nonce().is_some(), "AES seals it");
    assert!(matches!(keys.try_open(&sealed), Ok(p) if p.as_slice() == b"hunter2"));
    assert_eq!(keys.place(), KeyPlace::Heap);
}

#[cfg(windows)]
#[test]
fn kernel_round_trips() {
    use crate::kernel;
    assert_eq!(crate::key_place(), KeyPlace::Kernel);
    for plain in secrets() {
        let sealed = Sealed::new(&plain);
        assert!(sealed.open(|p| p == plain.as_slice()), "{} bytes didn't come back", plain.len());
        if plain.is_empty() {
            continue;
        }
        assert!(sealed.nonce().is_none(), "the kernel seals it, not AES");
        let raw = sealed.raw();
        // A whole number of blocks, as few as hold the secret.
        assert_eq!(raw.len(), plain.len().div_ceil(16) * 16);
        if (4..=256).contains(&plain.len()) {
            assert!(!plain.windows(4).any(|part| raw.windows(4).any(|w| w == part)), "{} bytes are in the seal in clear", plain.len());
        }
    }
    let clear = *b"0123456789abcdef0123456789abcdef";
    let mut buf = clear;
    kernel::protect(&mut buf).expect("the kernel seals 32 bytes");
    assert_ne!(buf, clear);
    kernel::unprotect(&mut buf).expect("the kernel opens what it sealed");
    assert_eq!(buf, clear);
    // A length that isn't a whole number of blocks is refused before the kernel is called.
    assert!(kernel::protect(&mut [0u8; 15]).is_err());
    assert!(kernel::protect(&mut []).is_err());
    assert!(kernel::unprotect(&mut [0u8; 17]).is_err());
}

#[test]
fn a_seal_goes_from_thread_to_thread() {
    fn shared<T: Send + Sync>() {}
    shared::<Sealed>();
    let sealed = Sealed::new(b"hunter2");
    let back = std::thread::spawn(move || sealed.open(|p| p == b"hunter2")).join().expect("the thread ran");
    assert!(back);
}

#[test]
fn a_report_says_whether_every_measure_was_taken() {
    let taken = Measure { name: "taken", outcome: Ok(()) };
    let failed = Measure { name: "failed", outcome: Err("Operation not permitted (os error 1)".to_string()) };
    assert!(!Report { measures: Vec::new() }.all_taken(), "nothing taken isn't everything taken");
    assert!(Report { measures: vec![taken.clone()] }.all_taken());
    assert!(!Report { measures: vec![taken, failed] }.all_taken());
}

/// Only in a debug build: in a release one, `harden` would close the test process, whose own
/// memory the copy probe reads.
#[cfg(debug_assertions)]
#[test]
fn a_debug_build_skips_the_measures_and_says_so() {
    let report = crate::harden();
    assert_eq!(report.measures, vec![Measure { name: "harden", outcome: Err("skipped: debug build".to_string()) }]);
    assert!(!report.all_taken());
    report.log();
}
