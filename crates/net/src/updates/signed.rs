// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Signed updates: a release's `SHA256SUMS.txt` signed with minisign (`SHA256SUMS.txt.minisig`)
//! by the project's own key, and checked against the public keys built in here before a checksum
//! in it is believed. The signature covers every file the release lists, by its checksum.
//! Adapted from upstream's `updates/signed.rs`.
//!
//! A checksum alone only proves a download is the file the release lists: whoever can change the
//! release's files (a leaked token that may upload, a changed copy on the way) changes both. The
//! private key is only in the release workflow's secret, so a release's files changed after it's
//! published, or a build published some other way, don't check out.
//!
//! The signature's trusted comment (signed with it) names the release, `Quatrelle <tag>`, so an
//! older release's signed checksums can't be passed off as a newer one's.
//!
//! Minisign's files are read here; the checking itself is `ring`'s Ed25519 and the `blake2`
//! crate's BLAKE2b, so signing adds no crate beyond `blake2` (already in the lock file). A public
//! key is `Ed`, an 8-byte key id and the 32-byte Ed25519 key, in base64. A signature file is four
//! lines: an untrusted comment; `ED` (Ed25519 over the file's BLAKE2b-512 hash), the key id and
//! the 64-byte signature, in base64; `trusted comment: …`; and the 64-byte signature of the first
//! signature followed by that comment, in base64. Everything is hostile: sizes are capped, base64
//! is read strictly, and nothing here can panic.

use blake2::{Blake2b512, Digest};
use ring::signature::{ED25519, UnparsedPublicKey};

use crate::{NetError, Result};

/// The project's minisign public keys (the second line of its `.pub` file, `RW…`) a release's
/// checksums must be signed with; two are listed while one key takes over from another. The
/// stable channel updates itself only while one is listed: it never installs without a signature.
pub const KEYS: &[&str] = &[
    // Key id D84B52B785316CDB, made on 14/12/2026; its secret half is the release environment's
    // QUATRELLE_UPDATE_KEY.
    "RWTbbDGFt1JL2PVDeyxrkIOOAZ2UkceU68nhWKMuZMpHVTwwcVgqxhFe",
];

/// The largest signature file read (minisign's are about 300 bytes).
pub(super) const MAX_SIG: usize = 4 << 10;

/// What the release workflow signs `tag`'s checksums with as the trusted comment.
pub fn trusted_comment(tag: &str) -> String {
    format!("Quatrelle {tag}")
}

/// Whether `sig` (a `.minisig` file's text) is a signature of `sums` by one of `keys`, made for
/// the release `tag`. A key that can't be read is passed over; a signature by none of them, of
/// other contents, or naming another release isn't taken; nor is one of minisign's legacy kind
/// (Ed25519 over the file itself, `-l`): only what minisign 0.10 on writes, Ed25519 over the
/// file's BLAKE2b hash.
pub fn verify_sums(keys: &[&str], tag: &str, sums: &[u8], sig: &str) -> Result<()> {
    verify_with_comment(keys, tag, &trusted_comment(tag), sums, sig)
}

/// [`verify_sums`] for the trusted comment `comment` (`tag` only names the release in an error).
fn verify_with_comment(keys: &[&str], tag: &str, comment: &str, sums: &[u8], sig: &str) -> Result<()> {
    let refuse = |why: &str| Err(NetError::Protocol(format!("{tag}'s {why}; it isn't installed")));
    let Some(sig) = (sig.len() <= MAX_SIG).then(|| read_signature(sig)).flatten() else {
        return refuse("checksums signature can't be read");
    };
    let keys: Vec<Key> = keys.iter().filter_map(|k| read_key(k)).filter(|k| sig.prehashed && k.id == sig.key_id).collect();
    if keys.is_empty() {
        return refuse("checksums aren't signed with Quatrelle's key");
    }
    if !keys.iter().any(|key| signs(key, &sig, sums)) {
        return refuse("signature doesn't match its checksums");
    }
    // Checked only once the signature is: the comment is part of what's signed.
    if sig.comment != comment {
        return refuse("checksums are signed for another release");
    }
    Ok(())
}

/// A minisign public key.
struct Key {
    id: [u8; 8],
    ed25519: [u8; 32],
}

/// A minisign signature file, read.
struct Sig {
    /// Over the file's BLAKE2b-512 hash (`ED`), not the file itself (the legacy `Ed`).
    prehashed: bool,
    key_id: [u8; 8],
    signature: [u8; 64],
    comment: String,
    /// Of `signature` followed by `comment`.
    global: [u8; 64],
}

/// The public key a `.pub` file's second line (`RW…`) holds; `None` when it isn't one.
fn read_key(text: &str) -> Option<Key> {
    let raw = base64(text.trim())?;
    if raw.len() != 42 || raw.get(..2)? != b"Ed" {
        return None;
    }
    Some(Key { id: raw.get(2..10)?.try_into().ok()?, ed25519: raw.get(10..42)?.try_into().ok()? })
}

/// A `.minisig` file's four lines (Windows' line ends taken too); `None` when it isn't one.
fn read_signature(text: &str) -> Option<Sig> {
    let mut lines = text.lines();
    lines.next()?.strip_prefix("untrusted comment:")?;
    let raw = base64(lines.next()?.trim())?;
    let prehashed = match raw.get(..2)? {
        b"ED" => true,
        b"Ed" => false,
        _ => return None,
    };
    if raw.len() != 74 {
        return None;
    }
    let comment = lines.next()?.strip_prefix("trusted comment: ")?.to_string();
    let global = base64(lines.next()?.trim())?;
    // Nothing after it but empty lines.
    if lines.any(|l| !l.trim().is_empty()) {
        return None;
    }
    Some(Sig {
        prehashed,
        key_id: raw.get(2..10)?.try_into().ok()?,
        signature: raw.get(10..74)?.try_into().ok()?,
        comment,
        global: global.as_slice().try_into().ok()?,
    })
}

/// Whether `sig` is `key`'s signature of `data` and of its trusted comment. Only a prehashed one
/// (`ED`): the legacy kind isn't taken.
fn signs(key: &Key, sig: &Sig, data: &[u8]) -> bool {
    if !sig.prehashed || sig.key_id != key.id {
        return false;
    }
    let ed25519 = UnparsedPublicKey::new(&ED25519, key.ed25519);
    if ed25519.verify(&Blake2b512::digest(data), &sig.signature).is_err() {
        return false;
    }
    let mut global = sig.signature.to_vec();
    global.extend_from_slice(sig.comment.as_bytes());
    ed25519.verify(&global, &sig.global).is_ok()
}

/// Strict standard base64 (RFC 4648 §4): the padded alphabet only, no whitespace, no URL-safe
/// characters, padding only at the end and only as much as needed, unused bits zero. `None` for
/// anything else, or more than a signature file could hold.
fn base64(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() > MAX_SIG || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let value = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let groups = bytes.len() / 4;
    for (i, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let pad = chunk.iter().rev().take_while(|b| **b == b'=').count();
        if pad > 2 || (pad > 0 && i + 1 != groups) {
            return None;
        }
        let mut acc = 0u32;
        for b in chunk.get(..4 - pad)? {
            acc = (acc << 6) | u32::from(value(*b)?);
        }
        acc <<= 6 * pad as u32;
        let three = acc.to_be_bytes();
        let used = 3 - pad;
        // The bits past the data must be zero, so one text has one reading.
        if three.get(1 + used..)?.iter().any(|b| *b != 0) {
            return None;
        }
        out.extend_from_slice(three.get(1..1 + used)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests;
