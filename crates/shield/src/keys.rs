// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The key [`Sealed`] encrypts with, and its life: made at first use (32 bytes from the system's
//! randomness), kept for the life of the process, wiped by [`wipe_keys_at_exit`].
//!
//! Where it's kept ([`key_place`]): under Linux, in a page of secret memory when the kernel offers
//! it (`keys/secret_page.rs`), so a copy of the process's memory doesn't hold it; otherwise on the
//! heap, said once in the log. Under Windows the kernel seals (`kernel.rs`) and there's no key
//! here at all; one is made on the heap only if the kernel refuses.
//!
//! Each seal takes a fresh nonce: a counter, so two seals under the key never share one (no
//! birthday bound, no call to the system per seal). Each seal and each opening builds its
//! AES-256-GCM cipher in a function of its own and drops it there; the cipher wipes its key
//! schedule as it goes (`aes-gcm`'s `zeroize`). But the schedule's first two round keys are the
//! key itself, and making the cipher moves it from frame to frame: [`wipe_stack`] then writes
//! zeros over the stack it used. The lock is never held while a caller's closure runs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use aes_gcm::{AeadInOut, Aes256Gcm, KeyInit};
use zeroize::{Zeroize, Zeroizing};

use crate::sealed::{Inner, Sealed};

mod secret_page;

pub(crate) use secret_page::{SecretPage, secret_page};

/// The key's length: AES-256.
pub(crate) const KEY: usize = 32;

/// How much of the stack below a seal or an opening [`wipe_stack`] writes zeros over: well beyond
/// what making the cipher and using it take. Measured with the probe `the_key_isnt_in_a_copy` on
/// x86-64 (AES-NI): copies of the key were left down to between 13 and 14 KiB in a debug build,
/// between 3 and 4 KiB in an optimised one. It costs under 2 µs a seal or an opening, optimised.
const STACK_WIPE: usize = 32 << 10;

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

/// Wipes the key, as the last thing `main` does, or just before the process is ended by
/// `std::process::exit`. Every secret sealed before can no longer be opened, by anyone. Called
/// again, it does nothing.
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
    /// The page of secret memory a new key goes in, or why there's none.
    secret: fn() -> Result<SecretPage, String>,
    /// Whether the kernel refused to seal once (Windows): AES seals what comes after.
    #[cfg(windows)]
    kernel_refused: AtomicBool,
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

/// An AES-256 key, wiped when dropped, and the nonces it has used.
struct Key {
    store: KeyStore,
    sealed: u64,
}

/// Where a key is kept. Neither place ever moves the key itself.
pub(crate) enum KeyStore {
    /// In a page of secret memory.
    Secret(SecretPage),
    /// On the heap: a copy of the process's memory holds it.
    Heap(Box<Zeroizing<[u8; KEY]>>),
}

impl KeyStore {
    fn bytes(&self) -> &[u8; KEY] {
        match self {
            KeyStore::Secret(page) => page.key(),
            KeyStore::Heap(bytes) => bytes,
        }
    }

    fn bytes_mut(&mut self) -> &mut [u8; KEY] {
        match self {
            KeyStore::Secret(page) => page.key_mut(),
            KeyStore::Heap(bytes) => bytes,
        }
    }

    pub(crate) fn place(&self) -> KeyPlace {
        match self {
            KeyStore::Secret(_) => KeyPlace::SecretMemory,
            KeyStore::Heap(_) => KeyPlace::Heap,
        }
    }
}

/// Whether the log has said that the key is on the heap.
static SAID_HEAP: AtomicBool = AtomicBool::new(false);

/// Room for a new key, all zeros, for the caller to fill in place: in a page of secret memory if
/// `secret` maps one, otherwise on the heap, said once in the log.
pub(crate) fn make_key(secret: impl FnOnce() -> Result<SecretPage, String>) -> KeyStore {
    match secret() {
        Ok(page) => KeyStore::Secret(page),
        Err(why) => {
            if !SAID_HEAP.swap(true, Ordering::Relaxed) {
                log::warn!("shield: the key that seals secrets is on the heap, so a copy of the process's memory holds it: {why}");
            }
            KeyStore::Heap(Box::new(Zeroizing::new([0u8; KEY])))
        }
    }
}

impl Key {
    fn place(&self) -> KeyPlace {
        self.store.place()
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
}

/// Lends `f` the cipher for `key`, made here and dropped here (it wipes its key schedule then).
/// Never inlined, so the copies of the key schedule that making the cipher leaves behind are in
/// this function's frame and the ones below, which [`wipe_stack`], called next, writes over.
#[inline(never)]
fn with_cipher<R>(key: &[u8; KEY], f: impl FnOnce(&Aes256Gcm) -> R) -> R {
    let cipher = Aes256Gcm::new(key.into());
    f(&cipher)
}

/// Writes zeros over [`STACK_WIPE`] bytes of stack below the caller, where [`with_cipher`] has
/// just run: never inlined, its frame starts where that one started.
#[inline(never)]
fn wipe_stack() {
    let mut below = [0u64; STACK_WIPE / 8];
    below.zeroize();
    std::hint::black_box(&mut below);
}

impl Keys {
    pub(crate) const fn new() -> Keys {
        Keys::with(system_random, secret_page)
    }

    /// Keys for which the system has no randomness (to test what happens then). Under Windows,
    /// the kernel refused to seal: AES needs the randomness.
    #[cfg(test)]
    pub(crate) fn without_randomness() -> Keys {
        let keys = Keys::with(|_| false, secret_page);
        #[cfg(windows)]
        keys.kernel_refused.store(true, Ordering::Relaxed);
        keys
    }

    /// Keys sealed with AES under a key on the heap: no secret memory and, under Windows, a kernel
    /// that refused to seal (to test what happens then).
    #[cfg(test)]
    pub(crate) fn on_the_heap() -> Keys {
        let keys = Keys::with(system_random, || Err("ENOSYS (a test)".to_string()));
        #[cfg(windows)]
        keys.kernel_refused.store(true, Ordering::Relaxed);
        keys
    }

    const fn with(random: fn(&mut [u8]) -> bool, secret: fn() -> Result<SecretPage, String>) -> Keys {
        Keys {
            state: Mutex::new(State::NotYet),
            random,
            secret,
            #[cfg(windows)]
            kernel_refused: AtomicBool::new(false),
            said_unsealed: AtomicBool::new(false),
            said_unreadable: AtomicBool::new(false),
        }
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
            // Filled in place: the key is never anywhere else.
            let mut store = make_key(self.secret);
            if (self.random)(store.bytes_mut()) {
                *state = State::Ready(Key { store, sealed: 0 });
            }
        }
    }

    /// Seals `plain`, a copy of which is encrypted in place: it never grows, so no copy in clear
    /// is left behind a reallocation. Kept as it is, said once in the log, if no key can be made.
    pub(crate) fn seal(&self, plain: &[u8]) -> Result<Sealed, Closed> {
        if plain.is_empty() {
            return Ok(Sealed::default());
        }
        #[cfg(windows)]
        if let Some(sealed) = self.kernel_seal(plain)? {
            return Ok(sealed);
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
        let tag = with_cipher(key.store.bytes(), |cipher| cipher.encrypt_inout_detached(&nonce.into(), b"", data.as_mut_slice().into()));
        drop(state);
        wipe_stack();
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
            #[cfg(windows)]
            Inner::Kernel { data, len } => return self.kernel_open(data, *len),
            Inner::Aes { nonce, tag, data } => (nonce, tag, data),
        };
        let mut plain = Zeroizing::new(data.to_vec());
        let state = self.lock();
        let opened = match &*state {
            State::Closed(_) => return Err(Closed),
            State::NotYet => false,
            State::Ready(key) => with_cipher(key.store.bytes(), |cipher| {
                cipher.decrypt_inout_detached(nonce.into(), b"", plain.as_mut_slice().into(), tag.into()).is_ok()
            }),
        };
        drop(state);
        wipe_stack();
        if !opened {
            plain.zeroize();
            self.unreadable();
        }
        Ok(plain)
    }

    /// Says once in the log that a seal couldn't be opened.
    fn unreadable(&self) {
        if !self.said_unreadable.swap(true, Ordering::Relaxed) {
            log::error!("shield: a sealed secret couldn't be opened (sealed under another key, or damaged)");
        }
    }

    /// Wipes the key: nothing is sealed or opened any more.
    pub(crate) fn close(&self) {
        let mut state = self.lock();
        let was = self.place_now(&state);
        if let State::Ready(key) = &mut *state {
            key.store.bytes_mut().zeroize();
        }
        *state = State::Closed(was);
    }

    /// Where the key is (made now if it wasn't yet), or was once wiped.
    pub(crate) fn place(&self) -> KeyPlace {
        let mut state = self.lock();
        if let State::Closed(was) = &*state {
            return *was;
        }
        #[cfg(windows)]
        if self.kernel_seals() {
            return KeyPlace::Kernel;
        }
        self.ready(&mut state);
        self.place_now(&state)
    }

    /// Where the key is now, without making it.
    fn place_now(&self, state: &State) -> KeyPlace {
        match state {
            State::Closed(was) => *was,
            #[cfg(windows)]
            _ if !self.kernel_refused.load(Ordering::Relaxed) => KeyPlace::Kernel,
            State::NotYet => KeyPlace::Unsealed,
            State::Ready(key) => key.place(),
        }
    }

    /// The key masked by `mask` (`key ^ mask`), computed without a copy of the key in clear: for
    /// the probe that looks for the key in memory. `None` if there's no key.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn with_key_masked(&self, mask: &[u8; KEY]) -> Option<[u8; KEY]> {
        let state = self.lock();
        let State::Ready(key) = &*state else { return None };
        let mut masked = [0u8; KEY];
        for ((to, k), m) in masked.iter_mut().zip(key.store.bytes()).zip(mask) {
            *to = k ^ m;
        }
        Some(masked)
    }

    /// Where the page of secret memory that holds the key is, if it's there.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn key_address(&self) -> Option<usize> {
        match &*self.lock() {
            State::Ready(Key { store: KeyStore::Secret(page), .. }) => Some(page.address()),
            _ => None,
        }
    }
}

/// Sealing by the kernel (Windows), and AES under a key on the heap if it refuses.
#[cfg(windows)]
impl Keys {
    /// `plain` sealed by the kernel; `None` if it refuses (now or before), for AES to seal it.
    fn kernel_seal(&self, plain: &[u8]) -> Result<Option<Sealed>, Closed> {
        if matches!(*self.lock(), State::Closed(_)) {
            return Err(Closed);
        }
        if self.kernel_refused.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match crate::kernel::seal(plain) {
            Ok(inner) => Ok(Some(Sealed { inner })),
            Err(code) => {
                self.kernel_refuses(code);
                Ok(None)
            }
        }
    }

    /// A copy of what the kernel sealed in `data`, or an empty one if it can't be opened.
    fn kernel_open(&self, data: &[u8], len: usize) -> Result<Zeroizing<Vec<u8>>, Closed> {
        if matches!(*self.lock(), State::Closed(_)) {
            return Err(Closed);
        }
        Ok(crate::kernel::open(data, len).unwrap_or_else(|_| {
            self.unreadable();
            Zeroizing::new(Vec::new())
        }))
    }

    /// Whether the kernel seals: tried on a block of zeros, unless it refused before.
    fn kernel_seals(&self) -> bool {
        if self.kernel_refused.load(Ordering::Relaxed) {
            return false;
        }
        match crate::kernel::protect(&mut [0u8; 16]) {
            Ok(()) => true,
            Err(code) => {
                self.kernel_refuses(code);
                false
            }
        }
    }

    /// From now on AES seals, its key on the heap; said once in the log.
    fn kernel_refuses(&self, code: u32) {
        if !self.kernel_refused.swap(true, Ordering::Relaxed) {
            log::warn!("shield: the kernel refused to seal a secret (Windows error {code}); AES seals them from now on, its key on the heap");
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
