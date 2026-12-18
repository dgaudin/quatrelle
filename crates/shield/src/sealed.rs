// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! [`Sealed`]: a secret kept encrypted in memory, in clear only while it's used.

use std::fmt;

use zeroize::Zeroizing;

use crate::keys::{self, Closed, KEYS};

/// A secret (a password, a token, a key) kept encrypted in memory, under the process's key.
///
/// It's in clear only while [`open`](Sealed::open) lends it, in a copy wiped afterwards: a copy
/// of the process's memory holds the sealed secret, not the secret. `Debug` says only its length;
/// there's no `Serialize`. `Clone` seals a copy again (under a new nonce); `==` opens both.
#[derive(Default)]
pub struct Sealed {
    pub(crate) inner: Inner,
}

#[derive(Default)]
pub(crate) enum Inner {
    /// Nothing to hide: an empty secret, or [`Sealed::default`]. Never encrypted.
    #[default]
    Empty,
    /// AES-256-GCM under the process's key: `data` is the ciphertext, as long as the secret, and
    /// wiped when dropped.
    Aes { nonce: [u8; 12], tag: [u8; 16], data: Zeroizing<Vec<u8>> },
    /// Encrypted by the kernel (Windows, `kernel.rs`): `data` is the secret padded with zeros to
    /// a whole number of 16-byte blocks, `len` its length.
    #[cfg(windows)]
    Kernel { data: Zeroizing<Vec<u8>>, len: usize },
    /// Kept as it is, because no key could be made (said in the log); wiped when dropped.
    Plain(Zeroizing<Vec<u8>>),
}

impl Sealed {
    /// Seals a copy of `plain`. The caller wipes `plain` itself (a [`Zeroizing`] buffer does).
    pub fn new(plain: &[u8]) -> Sealed {
        match KEYS.seal(plain) {
            Ok(sealed) => sealed,
            Err(Closed) => keys::wait_for_the_end(),
        }
    }

    /// Seals `s`, then wipes it (all its capacity, not only its length).
    pub fn from_string(s: String) -> Sealed {
        let s = Zeroizing::new(s);
        Sealed::new(s.as_bytes())
    }

    /// Lends the secret in clear to `f`, in a copy wiped once `f` returns. A seal that can't be
    /// opened (said once in the log) lends `&[]`.
    pub fn open<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        match &self.inner {
            Inner::Empty => f(&[]),
            Inner::Plain(plain) => f(plain),
            _ => match KEYS.try_open(self) {
                Ok(plain) => f(&plain),
                Err(Closed) => keys::wait_for_the_end(),
            },
        }
    }

    /// Lends the secret to `f` as text. `None` if it isn't UTF-8, or if it can't be opened (it
    /// would come out empty though it wasn't when it was sealed).
    pub fn open_str<R>(&self, f: impl FnOnce(&str) -> R) -> Option<R> {
        let len = self.len();
        self.open(|plain| if plain.len() == len { std::str::from_utf8(plain).ok().map(f) } else { None })
    }

    /// The secret's length, in bytes.
    pub fn len(&self) -> usize {
        match &self.inner {
            Inner::Empty => 0,
            Inner::Aes { data, .. } => data.len(),
            Inner::Plain(plain) => plain.len(),
            #[cfg(windows)]
            Inner::Kernel { len, .. } => *len,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sealed({} bytes)", self.len())
    }
}

impl Clone for Sealed {
    /// The same secret, sealed again. A seal that can't be opened is copied as it is.
    fn clone(&self) -> Sealed {
        let len = self.len();
        self.open(|plain| if plain.len() == len { Sealed::new(plain) } else { Sealed { inner: self.inner.copy() } })
    }
}

impl Inner {
    /// The same bytes, as they are.
    fn copy(&self) -> Inner {
        match self {
            Inner::Empty => Inner::Empty,
            Inner::Aes { nonce, tag, data } => Inner::Aes { nonce: *nonce, tag: *tag, data: data.clone() },
            Inner::Plain(plain) => Inner::Plain(plain.clone()),
            #[cfg(windows)]
            Inner::Kernel { data, len } => Inner::Kernel { data: data.clone(), len: *len },
        }
    }
}

impl PartialEq for Sealed {
    /// Opens both, and compares them in a time that doesn't depend on where they differ. A seal
    /// that can't be opened equals only itself.
    fn eq(&self, other: &Sealed) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        let len = self.len();
        if other.len() != len {
            return false;
        }
        self.open(|a| other.open(|b| a.len() == len && b.len() == len && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0))
    }
}

impl Eq for Sealed {}

#[cfg(test)]
impl Sealed {
    /// What the seal keeps, as it is in memory: nonce, tag and ciphertext (or the plain bytes, or
    /// what the kernel encrypted).
    pub(crate) fn raw(&self) -> Vec<u8> {
        match &self.inner {
            Inner::Empty => Vec::new(),
            Inner::Aes { nonce, tag, data } => [nonce.as_slice(), tag.as_slice(), data.as_slice()].concat(),
            Inner::Plain(plain) => plain.to_vec(),
            #[cfg(windows)]
            Inner::Kernel { data, .. } => data.to_vec(),
        }
    }

    /// The nonce it was sealed under, if AES sealed it.
    pub(crate) fn nonce(&self) -> Option<[u8; 12]> {
        match &self.inner {
            Inner::Aes { nonce, .. } => Some(*nonce),
            _ => None,
        }
    }
}
