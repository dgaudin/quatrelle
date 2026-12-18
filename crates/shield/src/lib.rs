// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle's secrets kept out of other programs' reach (native only).
//!
//! * [`harden`]: the process closed to the other programs of the account, called at the very start
//!   of `main`: under Windows an access list on the process and on each of its threads (renewed
//!   every 10 seconds for the threads born since) that leaves the account only what sees, waits for
//!   and stops it, and the old extension points refused; under Linux not dumpable (no `ptrace`, no
//!   `/proc/<pid>/mem`, no core dump), under FreeBSD not traceable, under macOS no core dump and no
//!   debugger. It gives a [`Report`] of its measures, none of them fatal, for the log.
//! * [`Sealed`]: a secret (a password, a token, a key) kept encrypted in memory, in clear only
//!   while [`Sealed::open`] lends it, in a copy wiped afterwards. Under Windows the kernel seals
//!   it (`CryptProtectMemory`), under a key it keeps for the process. Elsewhere, and if the kernel
//!   refuses, AES-256-GCM, a fresh nonce for each seal, under a key of 32 random bytes made at
//!   first use: under Linux in a page of secret memory (`memfd_secret`) when the kernel offers it,
//!   otherwise on the heap. A copy of the process's memory holds the key only when it's on the
//!   heap; [`key_place`] says where it is.
//! * [`wipe_keys_at_exit`]: the key wiped, as the last thing `main` does.
//! * [`Zeroizing`]: a buffer wiped when dropped, for the copies of a secret that are only passing
//!   through (what the keychain gives, a request being built).
//!
//! The one crate of the workspace allowed `unsafe` code (the owner's decision, 2026-12-15), for
//! the system calls that close the process and keep the key out of a copy of its memory. Its
//! public interface is entirely safe, every `unsafe` block says why it's sound in a `// SAFETY:`
//! comment, and `cargo xtask unsafe` keeps `unsafe` out of every other crate.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod harden;
#[cfg(windows)]
mod kernel;
mod keys;
mod sealed;

pub use harden::{Measure, Report, harden};
pub use keys::{KeyPlace, key_place, wipe_keys_at_exit};
pub use sealed::Sealed;
pub use zeroize::Zeroizing;

#[cfg(test)]
mod tests;
