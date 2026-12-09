// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Messages: signed (detached, cleartext, or inside), encrypted and decrypted.

use pgp::composed::{
    ArmorOptions, CleartextSignedMessage, Deserializable as _, DetachedSignature, Esk, Message, MessageBuilder, SignedSecretKey, SubpacketConfig,
};
use pgp::crypto::hash::HashAlgorithm;
use pgp::crypto::sym::SymmetricKeyAlgorithm;
use pgp::packet::{Signature, SignatureType, Subpacket, SubpacketData};
use pgp::types::{EcdsaPublicParams, KeyDetails, KeyVersion, Password, PublicParams, SigningKey, VerifyingKey};

use crate::keys::{Part, Problem, analyse, hex, id_of, key_id, parse_public, rsa_bits};
use crate::rng::Compat;
use crate::{Error, MAX, RSA_BROKEN_BELOW_BITS, RSA_MIN_BITS, guard, stamp};

/// What a signature says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// It holds, made by `keys[key]` (of the keys given to check it with) at `at`; `weak`: why it
    /// no longer proves much (empty: it does). `until`: when it stops counting, the caller's to
    /// compare with the time: the end of the part of the key that made it (a signing subkey runs
    /// out on its own), or the signature's own when it has one and that's sooner.
    Good { key: usize, at: Option<i64>, weak: Vec<Weakness>, until: Option<i64> },
    /// It was made by one of the keys given, and it doesn't hold: what it covers was changed.
    Bad,
    /// It was made by one of the keys given, with an RSA key of this many bits, under
    /// [`crate::RSA_BROKEN_BELOW_BITS`]: it proves nothing, whatever it covers.
    ShortKey(usize),
    /// It was made by a key not given (its key ID, hex).
    Unknown(String),
}

/// What [`decrypt`] or [`open`] found inside.
#[derive(Clone, PartialEq, Eq)]
pub struct Decrypted {
    pub data: Vec<u8>,
    /// Signed inside: what the signature says (`None`: not signed).
    pub check: Option<Check>,
}

impl std::fmt::Debug for Decrypted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Decrypted").field("data", &self.data.len()).field("check", &self.check).finish()
    }
}

/// Why a signature that holds no longer proves much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weakness {
    /// Its digest is SHA-1, or older (MD5, RIPEMD-160).
    Sha1,
    /// It was made with an RSA key of this many bits, under [`crate::RSA_MIN_BITS`].
    ShortKey(usize),
}

fn weak(s: &Signature) -> Vec<Weakness> {
    let mut out = Vec::new();
    if matches!(s.hash_alg(), Some(HashAlgorithm::Sha1 | HashAlgorithm::Md5 | HashAlgorithm::Ripemd160)) {
        out.push(Weakness::Sha1);
    }
    out
}

fn when(s: &Signature) -> Option<i64> {
    s.created().map(|t| i64::from(t.as_secs()))
}

/// Whether `s` is a signature over a message: binary or text. A standalone or timestamp
/// signature covers one byte of what it's checked over, and the others sign keys: none of them
/// says anything about a message, whoever made it.
fn over_a_message(s: &Signature) -> bool {
    matches!(s.typ(), Some(SignatureType::Binary | SignatureType::Text))
}

/// When a signature says it runs out itself (few do).
fn runs_out(s: &Signature) -> Option<i64> {
    let secs = s.signature_expiration_time().map(|d| std::time::Duration::from(d).as_secs()).unwrap_or(0);
    (secs > 0).then(|| when(s).unwrap_or(0).saturating_add(i64::try_from(secs).unwrap_or(i64::MAX)))
}

/// The sooner of two ends (`None`: no end).
fn sooner(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The key ID a signature names as its maker: from its fingerprint (a version 6 key's first 64
/// bits, a version 4 key's last), else as it says it.
fn issuer(s: &Signature) -> String {
    let id = s.issuer_fingerprint().iter().find_map(|fp| id_of(fp)).or_else(|| s.issuer_key_id().first().map(|id| **id));
    id.map(|id| hex(id.as_ref())).unwrap_or_default()
}

/// A part of a key that may have signed: the primary key or a subkey.
#[derive(Clone, Copy)]
enum Component<'a> {
    Primary(&'a pgp::packet::PublicKey),
    Sub(&'a pgp::packet::PublicSubkey),
}

impl Component<'_> {
    fn as_dyn(&self) -> &dyn VerifyingKey {
        match self {
            Component::Primary(k) => *k,
            Component::Sub(k) => *k,
        }
    }

    /// `s` checked over `data` with this part.
    fn verifies(&self, s: &Signature, data: &[u8]) -> bool {
        match self {
            Component::Primary(k) => s.verify(*k, data).is_ok(),
            Component::Sub(k) => s.verify(*k, data).is_ok(),
        }
    }
}

/// Whether `part` is the key `s` names as its maker.
fn names(s: &Signature, part: &dyn VerifyingKey) -> bool {
    let fp = part.fingerprint();
    s.issuer_fingerprint().iter().any(|f| **f == fp) || key_id(part).is_some_and(|id| s.issuer_key_id().iter().any(|k| **k == id))
}

/// `s` checked by `verify` with each of `keys` (binary public keys) that could have made it. One
/// made with an RSA key too short to prove anything isn't checked at all, nor one made with a
/// subkey bound by such a primary key.
fn check(s: &Signature, keys: &[&[u8]], verify: &dyn Fn(Component<'_>) -> bool) -> Check {
    let mut named = false;
    let mut short = None;
    for (i, data) in keys.iter().enumerate() {
        let Ok(key) = parse_public(data) else { continue };
        for (part, _, until) in analyse(&key).sign {
            let c = match part {
                Part::Primary => Component::Primary(&key.primary_key),
                Part::Sub(n) => match key.public_subkeys.get(n) {
                    Some(sub) => Component::Sub(&sub.key),
                    None => continue,
                },
            };
            if !names(s, c.as_dyn()) {
                continue;
            }
            named = true;
            // A subkey is only as strong as the primary key that binds it: the shorter counts.
            let mut bits = rsa_bits(c.as_dyn().public_params());
            if matches!(c, Component::Sub(_))
                && let Some(p) = rsa_bits(key.primary_key.public_params())
            {
                bits = Some(bits.map_or(p, |b| b.min(p)));
            }
            if let Some(b) = bits.filter(|b| *b < RSA_BROKEN_BELOW_BITS) {
                short = Some(b);
                continue;
            }
            if over_a_message(s) && verify(c) {
                let mut weak = weak(s);
                if let Some(b) = bits.filter(|b| *b < RSA_MIN_BITS) {
                    weak.push(Weakness::ShortKey(b));
                }
                return Check::Good { key: i, at: when(s), weak, until: sooner(until, runs_out(s)) };
            }
        }
    }
    match short {
        Some(bits) => Check::ShortKey(bits),
        None if named => Check::Bad,
        None => Check::Unknown(issuer(s)),
    }
}

fn detached(signature: &[u8]) -> Result<DetachedSignature, Error> {
    if signature.len() > MAX {
        return Err(Error::TooBig);
    }
    DetachedSignature::from_reader_single(signature).map(|(s, _)| s).map_err(|_| Error::Malformed("the signature can't be read"))
}

/// The detached `signature` (armored or binary) over `data`, checked with `keys` (binary public
/// keys: those that could have made it).
pub fn verify(data: &[u8], signature: &[u8], keys: &[&[u8]]) -> Result<Check, Error> {
    guard(Error::Malformed("the signature can't be read"), || {
        let sig = detached(signature)?;
        Ok(check(&sig.signature, keys, &|c| c.verifies(&sig.signature, data)))
    })
}

/// A cleartext-signed text (`-----BEGIN PGP SIGNED MESSAGE-----`): the text that was signed
/// (CRLF line ends), and what its signature says.
pub fn verify_cleartext(armored: &[u8], keys: &[&[u8]]) -> Result<(String, Check), Error> {
    if armored.len() > MAX {
        return Err(Error::TooBig);
    }
    guard(Error::Malformed("the signed text can't be read"), || {
        let text = String::from_utf8_lossy(armored);
        let (csf, _) = CleartextSignedMessage::from_string(&text).map_err(|_| Error::Malformed("the signed text can't be read"))?;
        let signed = csf.signed_text();
        let sig = csf.signatures().first().ok_or(Error::Malformed("the signed text has no signature"))?;
        let found = check(sig, keys, &|c| c.verifies(sig, signed.as_bytes()));
        Ok((signed, found))
    })
}

/// Whether `data` (armored or binary) is an encrypted message.
pub fn is_encrypted(data: &[u8]) -> bool {
    data.len() <= MAX && guard(Error::Decrypt, || Ok(Message::from_reader(data).is_ok_and(|(m, _)| m.is_encrypted()))).unwrap_or(false)
}

/// The key IDs (hex) an encrypted message is addressed to (a hidden recipient isn't named).
pub fn recipients(data: &[u8]) -> Vec<String> {
    if data.len() > MAX {
        return Vec::new();
    }
    guard(Error::Decrypt, || {
        let Ok((Message::Encrypted { esk, .. }, _)) = Message::from_reader(data) else { return Ok(Vec::new()) };
        Ok(esk
            .iter()
            .filter_map(|e| match e {
                Esk::PublicKeyEncryptedSessionKey(p) => p.id().ok().map(|id| hex(id.as_ref())).filter(|h| h != "0000000000000000"),
                Esk::SymKeyEncryptedSessionKey(_) => None,
            })
            .take(64)
            .collect())
    })
    .unwrap_or_default()
}

/// `r` read to its end, at most `max` bytes: more is [`Error::TooBig`], found before the buffer
/// grows past `max` (`read_to_end` on a reader cut at `max + 1` doubles it to twice `max`). A
/// failure to read is `fail`.
pub(crate) fn read_capped(r: &mut impl std::io::Read, max: usize, fail: &Error) -> Result<Vec<u8>, Error> {
    let mut data = Vec::new();
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        let n = match r.read(&mut chunk) {
            Ok(0) => return Ok(data),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(fail.clone()),
        };
        let len = data.len().saturating_add(n);
        if len > max {
            return Err(Error::TooBig);
        }
        if len > data.capacity() {
            // Doubling, as a vector grows, but never past `max`.
            let want = data.capacity().saturating_mul(2).max(len).min(max);
            data.reserve_exact(want.saturating_sub(data.len()));
        }
        data.extend_from_slice(chunk.get(..n).unwrap_or_default());
    }
}

/// What a message that isn't encrypted (any more) holds: decompressed, read to its end (no more
/// than `max`), and its signature checked with `keys`.
fn unpack(msg: Message<'_>, keys: &[&[u8]], fail: Error, max: usize) -> Result<Decrypted, Error> {
    // Compressed, or signed over something compressed (a few layers deep at most).
    let mut msg = msg;
    for _ in 0..4 {
        msg = msg.decompress().map_err(|_| fail.clone())?;
    }
    if msg.is_compressed() || msg.is_encrypted() {
        return Err(fail);
    }
    let data = read_capped(&mut msg, max.min(MAX), &fail)?;
    let check = match &msg {
        Message::Signed { reader, .. } => {
            // The first signature that holds, else what the first says.
            let mut first = None;
            for i in 0..reader.num_signatures().min(16) {
                let Some(sig) = reader.signature(i) else { continue };
                let c = self::check(sig, keys, &|c| msg.verify_nested_explicit(i, c.as_dyn()).is_ok());
                if matches!(c, Check::Good { .. }) {
                    first = Some(c);
                    break;
                }
                first.get_or_insert(c);
            }
            first
        }
        _ => None,
    };
    Ok(Decrypted { data, check })
}

/// A signed (not encrypted) message, armored or binary: what it holds and its signature checked.
pub fn open(data: &[u8], keys: &[&[u8]]) -> Result<Decrypted, Error> {
    open_within(data, keys, MAX)
}

/// [`open`], for a message that may hold `max` bytes at most ([`Error::TooBig`] past it, found
/// before more is decompressed): what's read where it can't take long, a block in a text.
pub fn open_within(data: &[u8], keys: &[&[u8]], max: usize) -> Result<Decrypted, Error> {
    if data.len() > MAX {
        return Err(Error::TooBig);
    }
    let bad = Error::Malformed("the signed message can't be read");
    guard(bad.clone(), || {
        let (msg, _) = Message::from_reader(data).map_err(|_| bad.clone())?;
        if msg.is_encrypted() {
            return Err(Error::Decrypt);
        }
        unpack(msg, keys, bad, max)
    })
}

/// A secret key (binary), read. rPGP can panic reading a hostile one (an RSA key whose two primes
/// are the same): only ever called behind [`guard`].
pub(crate) fn secret(data: &[u8]) -> Result<SignedSecretKey, Error> {
    if data.len() > MAX {
        return Err(Error::TooBig);
    }
    SignedSecretKey::from_bytes(data).map_err(|_| Error::Malformed("the secret key can't be read"))
}

/// `data` (armored or binary) decrypted with one of `secrets` (binary secret keys, unlocked), and
/// a signature inside checked with `keys`. A message integrity check that fails is a failure to
/// decrypt: nothing of what was inside comes out.
pub fn decrypt(data: &[u8], secrets: &[&[u8]], keys: &[&[u8]]) -> Result<Decrypted, Error> {
    if data.len() > MAX {
        return Err(Error::TooBig);
    }
    guard(Error::Decrypt, || {
        let mine: Vec<SignedSecretKey> = secrets.iter().filter_map(|s| secret(s).ok()).collect();
        if mine.is_empty() {
            return Err(Error::Decrypt);
        }
        let (msg, _) = Message::from_reader(data).map_err(|_| Error::Malformed("the encrypted message can't be read"))?;
        if !msg.is_encrypted() {
            return Err(Error::Malformed("it isn't encrypted"));
        }
        let none = Password::empty();
        let msg = msg.decrypt_with_keys(mine.iter().map(|_| &none).collect(), mine.iter().collect()).map_err(|_| Error::Decrypt)?;
        if msg.is_encrypted() {
            return Err(Error::Decrypt);
        }
        unpack(msg, keys, Error::Decrypt, MAX)
    })
}

/// What a signature made now by `key` says of itself: its maker and time (`now`).
fn subpackets(key: &dyn SigningKey, now: i64) -> Result<SubpacketConfig, Error> {
    let fail = |_| Error::Failed("the signature can't be made".into());
    let hashed = vec![
        Subpacket::regular(SubpacketData::IssuerFingerprint(key.fingerprint())).map_err(fail)?,
        Subpacket::regular(SubpacketData::SignatureCreationTime(stamp(now))).map_err(fail)?,
    ];
    // A version 6 signature names its maker by fingerprint only (RFC 9580 § 5.2.3.12).
    let mut unhashed = Vec::new();
    if key.version() == KeyVersion::V4 {
        unhashed.push(Subpacket::regular(SubpacketData::IssuerKeyId(key.legacy_key_id())).map_err(fail)?);
    }
    Ok(SubpacketConfig::UserDefined { hashed, unhashed })
}

/// The digest a signature by `key` is made with: SHA-256, unless its algorithm needs a longer one
/// (RFC 9580 § 5.2.3): Ed448 at least 512 bits, ECDSA as long as its curve, P-521 512 bits.
fn digest_for(key: &dyn SigningKey) -> HashAlgorithm {
    match key.public_params() {
        PublicParams::Ed448(_) | PublicParams::ECDSA(EcdsaPublicParams::P521 { .. }) => HashAlgorithm::Sha512,
        PublicParams::ECDSA(EcdsaPublicParams::P384 { .. }) => HashAlgorithm::Sha384,
        _ => HashAlgorithm::Sha256,
    }
}

/// The part of `key` that signs (the newest that may), as rPGP signs with it.
enum Signer<'a> {
    Primary(&'a pgp::packet::SecretKey),
    Sub(&'a pgp::packet::SecretSubkey),
}

fn signer(key: &SignedSecretKey, now: i64) -> Result<Signer<'_>, Error> {
    let public = key.to_public_key();
    let a = analyse(&public);
    let usable = a.sign.iter().filter(|(_, made, until)| *made <= now.saturating_add(86_400) && until.is_none_or(|u| u > now));
    let Some((part, _, _)) = usable.max_by_key(|(p, made, _)| (matches!(p, Part::Sub(_)), *made)) else { return Err(Error::CantSign) };
    match part {
        Part::Primary => Ok(Signer::Primary(&key.primary_key)),
        Part::Sub(n) => {
            let fp = public.public_subkeys.get(*n).map(|s| s.key.fingerprint()).ok_or(Error::CantSign)?;
            key.secret_subkeys.iter().find(|s| s.key.fingerprint() == fp).map(|s| Signer::Sub(&s.key)).ok_or(Error::CantSign)
        }
    }
}

/// A detached signature (armored) over `data`, made at `now` with `key` (a binary secret key,
/// unlocked): binary, as PGP/MIME signs the part exactly as sent, with the digest the key needs
/// (SHA-256 for most).
pub fn sign(data: &[u8], key: &[u8], now: i64, rng: &mut impl rand_core::CryptoRng) -> Result<String, Error> {
    guard(Error::Failed("the signature can't be made".into()), || {
        let mut rng = Compat(rng);
        let key = secret(key)?;
        let fail = |_| Error::Failed("the signature can't be made".into());
        let sig = match signer(&key, now)? {
            Signer::Primary(k) => {
                DetachedSignature::sign_binary_data_with_subpackets(&mut rng, k, &Password::empty(), digest_for(k), data, subpackets(k, now)?)
            }
            Signer::Sub(k) => {
                DetachedSignature::sign_binary_data_with_subpackets(&mut rng, k, &Password::empty(), digest_for(k), data, subpackets(k, now)?)
            }
        }
        .map_err(fail)?;
        sig.to_armored_string(ArmorOptions::default()).map_err(fail)
    })
}

/// `data` encrypted (AES-256, integrity protected, armored) to each of `recipients` (binary public
/// keys: each one's newest key that encrypts and is valid at `now`), signed inside with `signer`
/// (a binary secret key, unlocked) when given. A recipient whose key can't be encrypted to is an
/// error that names them (and says how long their key is, when it's RSA too short).
pub fn encrypt(data: &[u8], recipients: &[&[u8]], signer_key: Option<&[u8]>, now: i64, rng: &mut impl rand_core::CryptoRng) -> Result<String, Error> {
    guard(Error::Failed("it can't be encrypted".into()), || {
        let mut rng = Compat(rng);
        let fail = |_| Error::Failed("it can't be encrypted".into());
        let keys = recipients.iter().map(|r| parse_public(r)).collect::<Result<Vec<_>, _>>()?;
        if keys.is_empty() {
            return Err(Error::Failed("there's no one to encrypt it to".into()));
        }
        let signing = signer_key.map(secret).transpose()?;
        let mut builder = MessageBuilder::from_bytes("", data.to_vec()).seipd_v1(&mut rng, SymmetricKeyAlgorithm::AES256);
        for key in &keys {
            let a = analyse(key);
            let who = || a.info.emails.first().cloned().unwrap_or_else(|| a.info.key_id.clone());
            match a.info.encryptable(now) {
                Ok(()) => {}
                Err(Problem::ShortKey(bits)) => return Err(Error::ShortKey { who: who(), bits }),
                Err(_) => return Err(Error::CantEncrypt(who())),
            }
            let usable = a.encrypt.iter().filter(|(_, made, until)| *made <= now.saturating_add(86_400) && until.is_none_or(|u| u > now));
            let Some((part, _, _)) = usable.max_by_key(|(_, made, _)| *made) else { return Err(Error::CantEncrypt(who())) };
            match part {
                Part::Primary => builder.encrypt_to_key(&mut rng, &key.primary_key).map_err(fail)?,
                Part::Sub(n) => builder.encrypt_to_key(&mut rng, &key.public_subkeys.get(*n).ok_or(Error::CantEncrypt(who()))?.key).map_err(fail)?,
            };
        }
        if let Some(key) = &signing {
            match signer(key, now)? {
                Signer::Primary(k) => builder.sign_with_subpackets(k, Password::empty(), digest_for(k), subpackets(k, now)?),
                Signer::Sub(k) => builder.sign_with_subpackets(k, Password::empty(), digest_for(k), subpackets(k, now)?),
            };
        }
        builder.to_armored_string(&mut rng, ArmorOptions::default()).map_err(fail)
    })
}
