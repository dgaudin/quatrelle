// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The key [`Sealed`] encrypts with, and its life: made at first use (32 bytes from the system's
//! randomness), kept for the life of the process, wiped by [`wipe_keys_at_exit`].
//!
//! Each seal takes a fresh nonce: a counter, so two seals under the key never share one (no
//! birthday bound, no call to the system per seal). Each seal and each opening builds its
//! AES-256-GCM cipher under the lock and drops it there; the cipher wipes its key schedule as it
//! goes (`aes-gcm`'s `zeroize`). The lock is never held while a caller's closure runs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use aes_gcm::{AeadInOut, Aes256Gcm, KeyInit};
use zeroize::{Zeroize, Zeroizing};

use crate::sealed::{Inner, Sealed};

/// Where the key that seals secrets is kept, as [`key_place`] says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPlace {
    /// In the kernel, bound to the process (Windows' memory protection): a copy of the process's
    /// memory doesn't hold it.
    Kernel,
    /// In a page of secret memory (Linux): out of the kernel's own view, and of any copy of the
    /// process's memory.
    SecretMemory,
    /// In the process's ordinary memory: a copy of it holds the key with the sealed secrets.
    Heap,
    /// Nowhere: no key could be made (the system gave no randomness), so secrets are kept as they
    /// are. Said in the log.
    Unsealed,
}

/// Where the key that seals secrets is kept, made now if it wasn't yet. After
/// [`wipe_keys_at_exit`], where it was.
pub fn key_place() -> KeyPlace {
    KEYS.place()
}

/// Wipes the key, as the last thing `main` does. Every secret sealed before can no longer be
/// opened, by anyone.
///
/// A thread that opens or seals a secret afterwards (a worker still finishing) waits until the
/// process ends: it never gets an empty secret, which it could send to a server as the password
/// and count as a failed sign-in. So nothing may open or seal a secret on the main thread once
/// this is called.
pub fn wipe_keys_at_exit() {
    KEYS.close();
}

/// The process's keys.
pub(crate) static KEYS: Keys = Keys::new();

/// The keys were wiped at exit: nothing is sealed or opened any more.
#[derive(Debug)]
pub(crate) struct Closed;

/// Where the process keeps its key, and what has been done with it.
pub(crate) struct Keys {
    state: Mutex<State>,
    /// Fills a new key with randomness; false when the system has none to give.
    random: fn(&mut [u8]) -> bool,
    /// Whether the log has said that secrets are kept unsealed.
    said_unsealed: AtomicBool,
    /// Whether the log has said that a seal couldn't be opened.
    said_unreadable: AtomicBool,
}

enum State {
    /// No secret sealed yet: no key.
    NotYet,
    Ready(Key),
    /// Wiped at exit; where the key was.
    Closed(KeyPlace),
}

/// An AES-256 key on the heap, wiped when dropped, and the nonces it has used.
struct Key {
    bytes: Box<Zeroizing<[u8; 32]>>,
    sealed: u64,
}

impl Key {
    fn place(&self) -> KeyPlace {
        KeyPlace::Heap
    }

    /// The next nonce: never one used before under this key. `None` once 2^64 seals are made.
    fn next_nonce(&mut self) -> Option<[u8; 12]> {
        let n = self.sealed;
        self.sealed = n.checked_add(1)?;
        // Four zero bytes, then the counter.
        let mut nonce = [0u8; 12];
        for (to, from) in nonce.iter_mut().skip(4).zip(n.to_be_bytes()) {
            *to = from;
        }
        Some(nonce)
    }

    /// The cipher, for one seal or one opening; it wipes its key schedule when dropped.
    fn cipher(&self) -> Aes256Gcm {
        let key: &[u8; 32] = &self.bytes;
        Aes256Gcm::new(key.into())
    }
}

impl Keys {
    pub(crate) const fn new() -> Keys {
        Keys::with_random(system_random)
    }

    /// Keys for which the system has no randomness (to test what happens then).
    #[cfg(test)]
    pub(crate) const fn without_randomness() -> Keys {
        Keys::with_random(|_| false)
    }

    const fn with_random(random: fn(&mut [u8]) -> bool) -> Keys {
        Keys { state: Mutex::new(State::NotYet), random, said_unsealed: AtomicBool::new(false), said_unreadable: AtomicBool::new(false) }
    }

    /// The state, even if a thread panicked holding it (nothing under the lock can leave it half
    /// changed).
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes the key if there's none yet. It stays missing if the system has no randomness: the
    /// next use tries again.
    fn ready(&self, state: &mut State) {
        if matches!(state, State::NotYet) {
            let mut bytes = Box::new(Zeroizing::new([0u8; 32]));
            if (self.random)(&mut bytes[..]) {
                *state = State::Ready(Key { bytes, sealed: 0 });
            }
        }
    }

    /// Seals `plain`, a copy of which is encrypted in place: it never grows, so no copy in clear
    /// is left behind a reallocation. Kept as it is, said once in the log, if no key can be made.
    pub(crate) fn seal(&self, plain: &[u8]) -> Result<Sealed, Closed> {
        if plain.is_empty() {
            return Ok(Sealed::default());
        }
        let mut data = Zeroizing::new(plain.to_vec());
        let mut state = self.lock();
        self.ready(&mut state);
        let key = match &mut *state {
            State::Closed(_) => return Err(Closed),
            State::NotYet => return Ok(self.unsealed(data, "the system gave no randomness for a key")),
            State::Ready(key) => key,
        };
        let Some(nonce) = key.next_nonce() else {
            return Ok(self.unsealed(data, "the key has sealed all it can"));
        };
        let cipher = key.cipher();
        let tag = cipher.encrypt_inout_detached(&nonce.into(), b"", data.as_mut_slice().into());
        drop(cipher);
        drop(state);
        match tag {
            Ok(tag) => Ok(Sealed { inner: Inner::Aes { nonce, tag: tag.into(), data } }),
            // Only a secret over 64 GiB is refused, before anything is encrypted.
            Err(_) => Ok(self.unsealed(data, "the secret is too long to seal")),
        }
    }

    fn unsealed(&self, data: Zeroizing<Vec<u8>>, why: &str) -> Sealed {
        if !self.said_unsealed.swap(true, Ordering::Relaxed) {
            log::error!("shield: secrets are kept unsealed in memory: {why}");
        }
        Sealed { inner: Inner::Plain(data) }
    }

    /// A copy of the secret in clear, wiped when dropped; decrypted in the copy, never in place,
    /// so openings at the same time stay right. A seal that can't be opened (not under this key,
    /// or damaged) gives an empty copy, said once in the log. `Err(Closed)` once the keys are
    /// wiped: never an empty secret then.
    pub(crate) fn try_open(&self, sealed: &Sealed) -> Result<Zeroizing<Vec<u8>>, Closed> {
        let (nonce, tag, data) = match &sealed.inner {
            Inner::Empty => return Ok(Zeroizing::new(Vec::new())),
            Inner::Plain(plain) => return Ok(Zeroizing::new(plain.to_vec())),
            Inner::Aes { nonce, tag, data } => (nonce, tag, data),
        };
        let mut plain = Zeroizing::new(data.to_vec());
        let state = self.lock();
        let opened = match &*state {
            State::Closed(_) => return Err(Closed),
            State::NotYet => false,
            State::Ready(key) => {
                let cipher = key.cipher();
                let opened = cipher.decrypt_inout_detached(nonce.into(), b"", plain.as_mut_slice().into(), tag.into());
                drop(cipher);
                opened.is_ok()
            }
        };
        drop(state);
        if !opened {
            plain.zeroize();
            if !self.said_unreadable.swap(true, Ordering::Relaxed) {
                log::error!("shield: a sealed secret couldn't be opened (sealed under another key, or damaged)");
            }
        }
        Ok(plain)
    }

    /// Wipes the key: nothing is sealed or opened any more.
    pub(crate) fn close(&self) {
        let mut state = self.lock();
        let was = match &mut *state {
            State::Closed(was) => *was,
            State::NotYet => KeyPlace::Unsealed,
            State::Ready(key) => {
                key.bytes.zeroize();
                key.place()
            }
        };
        *state = State::Closed(was);
    }

    /// Where the key is (made now if it wasn't yet), or was once wiped.
    pub(crate) fn place(&self) -> KeyPlace {
        let mut state = self.lock();
        self.ready(&mut state);
        match &*state {
            State::NotYet => KeyPlace::Unsealed,
            State::Ready(key) => key.place(),
            State::Closed(was) => *was,
        }
    }
}

/// The system's randomness; false, said in the log, when it has none.
fn system_random(buf: &mut [u8]) -> bool {
    match getrandom::fill(buf) {
        Ok(()) => true,
        Err(e) => {
            log::error!("shield: no randomness for a key: {e}");
            false
        }
    }
}

/// Never returns: for a thread that asks for a secret after the keys were wiped at exit. It
/// waits for the process to end.
pub(crate) fn wait_for_the_end() -> ! {
    log::debug!("shield: a secret was asked for after the keys were wiped at exit; the thread waits for the end");
    loop {
        std::thread::park();
    }
}
