// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Encryption to and from ML-KEM keys (FIPS 203): `KEMRecipientInfo` (RFC 9629) in an
//! `OtherRecipientInfo`, as RFC 9936 has it for ML-KEM. The sender encapsulates a secret to the
//! recipient's public key, derives a key-encryption key from it with HKDF (RFC 5869: no salt, the
//! DER of `CMSORIforKEMOtherInfo` as its info) and wraps the content key with it (AES key wrap,
//! RFC 3394).
//!
//! Sent: HKDF-SHA256, with the AES-128 wrap for ML-KEM-512 and the AES-256 wrap for -768 and
//! -1024 (what RFC 9936 §2.2 has every implementation read), the recipient named by issuer and
//! serial number. Read: HKDF with SHA-256, -384 or -512, every AES wrap, the recipient named
//! either way, with keying material (`ukm`) when there's some (it goes in the info).
//!
//! Hostile: the ciphertext comes from a stranger. It has one length for each parameter set,
//! checked first; one that isn't the key's own decapsulates to a secret that unwraps nothing
//! (implicit rejection), so it ends in decrypting's one error; the key-encryption key must be as
//! long as the wrap's (RFC 9936 §2.2.1); a message can't make one's key decapsulate more than
//! [`TRIED_MAX`] times; the `ml-kem` crate is called behind [`crate::guard`].
#![allow(deprecated)] // ML-KEM's expanded private keys: RFC 9935 §6 still has them read.

use cms::cert::IssuerAndSerialNumber;
use cms::content_info::CmsVersion;
use cms::enveloped_data::{OtherRecipientInfo, RecipientIdentifier};
use cms::kemri::{CmsOriForKemOtherInfo, KemRecipientInfo};
use der::asn1::{ObjectIdentifier as Oid, OctetString};
use der::{Any, Decode as _, Encode as _};
use ml_kem::{Decapsulate as _, Encapsulate as _, ExpandedKeyEncoding as _, KeyExport as _};
use spki::AlgorithmIdentifierOwned;
use x509_cert::Certificate;

use crate::key::PqPrivate;
use crate::{Error, kari, oids, sign};

/// The most KEMRecipientInfos naming one's own certificate tried in one message (a message has
/// one for each of a person's certificates).
pub(crate) const TRIED_MAX: usize = 4;

/// An ML-KEM private key's seed, `d ‖ z` (RFC 9935 §6).
const SEED_LEN: usize = 64;

/// An ML-KEM parameter set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    L512,
    L768,
    L1024,
}

impl Level {
    pub(crate) fn of(oid: &Oid) -> Option<Level> {
        match *oid {
            oids::ML_KEM_512 => Some(Level::L512),
            oids::ML_KEM_768 => Some(Level::L768),
            oids::ML_KEM_1024 => Some(Level::L1024),
            _ => None,
        }
    }

    fn oid(self) -> Oid {
        match self {
            Level::L512 => oids::ML_KEM_512,
            Level::L768 => oids::ML_KEM_768,
            Level::L1024 => oids::ML_KEM_1024,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Level::L512 => "ML-KEM-512",
            Level::L768 => "ML-KEM-768",
            Level::L1024 => "ML-KEM-1024",
        }
    }

    /// A public (encapsulation) key's length in bytes (FIPS 203 §8, RFC 9935 §4).
    pub(crate) fn public_len(self) -> usize {
        match self {
            Level::L512 => 800,
            Level::L768 => 1184,
            Level::L1024 => 1568,
        }
    }

    /// A ciphertext's length in bytes (FIPS 203 §8).
    pub(crate) fn ciphertext_len(self) -> usize {
        match self {
            Level::L512 => 768,
            Level::L768 => 1088,
            Level::L1024 => 1568,
        }
    }

    /// An expanded private key's length in bytes (RFC 9935 §6).
    pub(crate) fn expanded_len(self) -> usize {
        match self {
            Level::L512 => 1632,
            Level::L768 => 2400,
            Level::L1024 => 3168,
        }
    }

    /// The key wrap sent with it, and its key's length (RFC 9936 §2.2).
    fn wrap(self) -> (Oid, u16) {
        match self {
            Level::L512 => (oids::AES128_WRAP, 16),
            Level::L768 | Level::L1024 => (oids::AES256_WRAP, 32),
        }
    }
}

/// The decapsulation key `form` holds, of the parameter set `$p`: from its seed (checked against
/// its expanded form when both are there, RFC 9935 §8), else from its expanded form (whose
/// public key hash `ml-kem` checks).
macro_rules! private_key {
    ($p:ty, $form:expr) => {{
        let form: &PqPrivate<'_> = $form;
        match (form.seed, form.expanded) {
            (Some(seed), expanded) => ml_kem::Seed::try_from(seed)
                .ok()
                .map(ml_kem::DecapsulationKey::<$p>::from_seed)
                .filter(|k| expanded.is_none_or(|e| k.to_expanded_bytes().as_slice() == e)),
            (None, Some(e)) => {
                ml_kem::ExpandedDecapsulationKey::<$p>::try_from(e).ok().and_then(|e| ml_kem::DecapsulationKey::<$p>::from_expanded(&e).ok())
            }
            (None, None) => None,
        }
    }};
}

/// The shared secret `$ct` decapsulates to with `$form`'s key, of the parameter set `$p`.
macro_rules! decapsulated {
    ($p:ty, $form:expr, $ct:expr) => {{
        let key = private_key!($p, $form).ok_or(Error::Decrypt)?;
        let ct = ml_kem::Ciphertext::<$p>::try_from($ct).map_err(|_| Error::Decrypt)?;
        Ok(key.decapsulate(&ct).to_vec())
    }};
}

/// A ciphertext and its shared secret, encapsulated to the public key `$key` of the parameter
/// set `$p`; `None` when `ml-kem` doesn't take the key.
macro_rules! encapsulated {
    ($p:ty, $key:expr, $rng:expr) => {{
        let key = ml_kem::Key::<ml_kem::EncapsulationKey<$p>>::try_from($key).ok();
        key.and_then(|k| ml_kem::EncapsulationKey::<$p>::new(&k).ok()).map(|k| {
            let (ct, secret) = k.encapsulate_with_rng($rng);
            (ct.to_vec(), secret.to_vec())
        })
    }};
}

/// The parameter set and private key forms of `key` (PKCS #8 DER), when it's an ML-KEM one.
fn private(key: &[u8]) -> Option<(Level, PqPrivate<'_>)> {
    let info = pkcs8::PrivateKeyInfoRef::from_der(key).ok()?;
    let level = Level::of(&info.algorithm.oid).filter(|_| info.algorithm.parameters.is_none())?;
    Some((level, crate::key::pq_private(info.private_key.as_bytes(), SEED_LEN, level.expanded_len())?))
}

/// The public key (its parameter set's identifier and its bytes) of the ML-KEM private key `key`
/// (PKCS #8 DER): `None` when it can't be read or doesn't hold together.
pub(crate) fn public_of(key: &[u8]) -> Option<(Oid, Vec<u8>)> {
    let (level, form) = private(key)?;
    let public = crate::guard(None, || match level {
        Level::L512 => private_key!(ml_kem::MlKem512, &form).map(|k| k.encapsulation_key().to_bytes().to_vec()),
        Level::L768 => private_key!(ml_kem::MlKem768, &form).map(|k| k.encapsulation_key().to_bytes().to_vec()),
        Level::L1024 => private_key!(ml_kem::MlKem1024, &form).map(|k| k.encapsulation_key().to_bytes().to_vec()),
    })?;
    Some((level.oid(), public))
}

/// The secret `ciphertext` decapsulates to with the ML-KEM private key `key` (PKCS #8 DER).
pub(crate) fn decapsulate(key: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, Error> {
    let (level, form) = private(key).ok_or(Error::Decrypt)?;
    if ciphertext.len() != level.ciphertext_len() {
        return Err(Error::Decrypt);
    }
    crate::guard(Err(Error::Decrypt), || match level {
        Level::L512 => decapsulated!(ml_kem::MlKem512, &form, ciphertext),
        Level::L768 => decapsulated!(ml_kem::MlKem768, &form, ciphertext),
        Level::L1024 => decapsulated!(ml_kem::MlKem1024, &form, ciphertext),
    })
}

/// The key-encryption key `secret` gives with the key derivation `kdf` (HKDF, RFC 8619), for
/// `wrap`, `kek_length` long, with `ukm` (RFC 9629 §5).
fn kek(kdf: &Oid, secret: &[u8], wrap: &AlgorithmIdentifierOwned, kek_length: u16, ukm: Option<&OctetString>) -> Option<Vec<u8>> {
    let info = CmsOriForKemOtherInfo { wrap: wrap.clone(), kek_length, ukm: ukm.cloned() }.to_der().ok()?;
    let mut out = vec![0u8; usize::from(kek_length)];
    let done = match *kdf {
        oids::HKDF_SHA256 => hkdf::Hkdf::<sha2::Sha256>::new(None, secret).expand(&info, &mut out).is_ok(),
        oids::HKDF_SHA384 => hkdf::Hkdf::<sha2::Sha384>::new(None, secret).expand(&info, &mut out).is_ok(),
        oids::HKDF_SHA512 => hkdf::Hkdf::<sha2::Sha512>::new(None, secret).expand(&info, &mut out).is_ok(),
        _ => false,
    };
    done.then_some(out)
}

fn algorithm(oid: Oid) -> AlgorithmIdentifierOwned {
    AlgorithmIdentifierOwned { oid, parameters: None }
}

/// The recipient info that gives `cert` (an ML-KEM certificate) the content key `cek`.
pub(crate) fn recipient(cert: &Certificate, cek: &[u8], rng: &mut impl rand_core::CryptoRng) -> Result<OtherRecipientInfo, Error> {
    let written = |_| Error::Malformed("can't be written");
    let unreadable = || Error::Malformed("a recipient's key can't be read");
    let spki = cert.tbs_certificate().subject_public_key_info();
    let level = Level::of(&spki.algorithm.oid).filter(|_| spki.algorithm.parameters.is_none()).ok_or_else(unreadable)?;
    let key = spki.subject_public_key.as_bytes().filter(|k| k.len() == level.public_len()).ok_or_else(unreadable)?;
    let (ct, secret) = crate::guard(None, || match level {
        Level::L512 => encapsulated!(ml_kem::MlKem512, key, rng),
        Level::L768 => encapsulated!(ml_kem::MlKem768, key, rng),
        Level::L1024 => encapsulated!(ml_kem::MlKem1024, key, rng),
    })
    .ok_or_else(unreadable)?;
    let (wrap_oid, kek_length) = level.wrap();
    let wrap = algorithm(wrap_oid);
    let kek = kek(&oids::HKDF_SHA256, &secret, &wrap, kek_length, None).ok_or(Error::Malformed("the key can't be wrapped"))?;
    let info = KemRecipientInfo {
        version: CmsVersion::V0,
        rid: RecipientIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: cert.tbs_certificate().issuer().clone(),
            serial_number: cert.tbs_certificate().serial_number().clone(),
        }),
        kem: algorithm(level.oid()),
        kem_ct: OctetString::new(ct).map_err(written)?,
        kdf: algorithm(oids::HKDF_SHA256),
        kek_length,
        ukm: None,
        wrap,
        encrypted_key: OctetString::new(kari::wrap(&kek, cek)?).map_err(written)?,
    };
    Ok(OtherRecipientInfo { ori_type: oids::ORI_KEM, ori_value: Any::encode_from(&info).map_err(written)? })
}

/// `ori`, when it's a KEMRecipientInfo.
fn read(ori: &OtherRecipientInfo) -> Option<KemRecipientInfo> {
    (ori.ori_type == oids::ORI_KEM).then(|| ori.ori_value.decode_as::<KemRecipientInfo>().ok()).flatten()
}

/// Whether `rid` names `me`, by issuer and serial number or by subject key identifier.
fn names(rid: &RecipientIdentifier, me: &Certificate) -> bool {
    match rid {
        RecipientIdentifier::IssuerAndSerialNumber(i) => {
            i.issuer == *me.tbs_certificate().issuer() && i.serial_number == *me.tbs_certificate().serial_number()
        }
        RecipientIdentifier::SubjectKeyIdentifier(s) => sign::key_id(me).is_some_and(|k| k == s.0.as_bytes()),
    }
}

/// Whether `ori` is a KEMRecipientInfo for `me`.
pub(crate) fn addressed_to(ori: &OtherRecipientInfo, me: &Certificate) -> bool {
    read(ori).is_some_and(|i| names(&i.rid, me))
}

/// The content key `ori` gives `me`, whose private key is `key`: `None` when it isn't a
/// KEMRecipientInfo for `me`.
pub(crate) fn content_key(ori: &OtherRecipientInfo, me: &Certificate, key: &mut dyn crate::PrivateKey) -> Option<Result<Vec<u8>, Error>> {
    let info = read(ori)?;
    names(&info.rid, me).then(|| open(&info, me, key))
}

fn open(info: &KemRecipientInfo, me: &Certificate, key: &mut dyn crate::PrivateKey) -> Result<Vec<u8>, Error> {
    let mine = &me.tbs_certificate().subject_public_key_info().algorithm.oid;
    let level = Level::of(&info.kem.oid).ok_or(Error::Decrypt)?;
    if info.version != CmsVersion::V0 || info.kem.oid != *mine || info.kem.parameters.is_some() || info.kdf.parameters.is_some() {
        return Err(Error::Decrypt);
    }
    let ct = info.kem_ct.as_bytes();
    if ct.len() != level.ciphertext_len() || kari::wrap_len(&info.wrap.oid) != Some(usize::from(info.kek_length)) {
        return Err(Error::Decrypt);
    }
    let secret = key.decapsulate(ct)?;
    let kek = kek(&info.kdf.oid, &secret, &info.wrap, info.kek_length, info.ukm.as_ref()).ok_or(Error::Decrypt)?;
    kari::unwrap(&kek, info.encrypted_key.as_bytes()).ok_or(Error::Decrypt)
}
