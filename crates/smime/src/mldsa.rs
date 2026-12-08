// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! ML-DSA (FIPS 204), the post-quantum signature, as certificates (RFC 9881) and CMS (RFC 9882)
//! use it: "pure" ML-DSA, over the whole message with an empty context, never HashML-DSA. A
//! certificate's signature covers its `tbsCertificate`; a CMS one the DER of its signed
//! attributes, as for RSA and ECDSA, the content's digest among them.
//!
//! One's own ML-DSA key, from a `.p12` file, signs: from its seed (RFC 9881 §6), "hedged" (with
//! fresh randomness, FIPS 204 §3.4).
//!
//! Hostile: the key and the signature come from a stranger's certificate and message. Each has
//! one length for each parameter set, checked before anything is read; the algorithm
//! identifiers have no parameters (RFC 9881 §2); the `ml-dsa` crate is called behind
//! [`crate::guard`].

use der::Decode as _;
use der::asn1::ObjectIdentifier;
use spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};

use crate::key::PqPrivate;
use crate::{Error, oids};

/// An ML-DSA private key's seed, ξ (RFC 9881 §6).
const SEED_LEN: usize = 32;

/// An ML-DSA parameter set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    L44,
    L65,
    L87,
}

impl Level {
    /// The parameter set an identifier (a key's or a signature's: they're the same) names.
    pub(crate) fn of(oid: &ObjectIdentifier) -> Option<Level> {
        match *oid {
            oids::ML_DSA_44 => Some(Level::L44),
            oids::ML_DSA_65 => Some(Level::L65),
            oids::ML_DSA_87 => Some(Level::L87),
            _ => None,
        }
    }

    pub(crate) fn oid(self) -> ObjectIdentifier {
        match self {
            Level::L44 => oids::ML_DSA_44,
            Level::L65 => oids::ML_DSA_65,
            Level::L87 => oids::ML_DSA_87,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Level::L44 => "ML-DSA-44",
            Level::L65 => "ML-DSA-65",
            Level::L87 => "ML-DSA-87",
        }
    }

    /// A public key's length in bytes (FIPS 204 Table 2, RFC 9881 §4).
    pub(crate) fn public_len(self) -> usize {
        match self {
            Level::L44 => 1312,
            Level::L65 => 1952,
            Level::L87 => 2592,
        }
    }

    /// A signature's length in bytes (FIPS 204 Table 2, RFC 9881 §3).
    pub(crate) fn signature_len(self) -> usize {
        match self {
            Level::L44 => 2420,
            Level::L65 => 3309,
            Level::L87 => 4627,
        }
    }

    /// An expanded private key's length in bytes (FIPS 204 Table 2, RFC 9881 §6).
    pub(crate) fn expanded_len(self) -> usize {
        match self {
            Level::L44 => 2560,
            Level::L65 => 4032,
            Level::L87 => 4896,
        }
    }

    /// Whether CMS may sign with it over a digest of `digest` (RFC 9882 §3.3, Table 1: at least
    /// as strong as the parameter set). Of that table, the SHA-2 and SHAKE256 digests are read;
    /// SHA-3 and SHAKE128 aren't, nor anything weaker than the level asks.
    pub(crate) fn suits(self, digest: &ObjectIdentifier) -> bool {
        match self {
            Level::L44 => [oids::SHA256, oids::SHA384, oids::SHA512, oids::SHAKE256].contains(digest),
            Level::L65 => [oids::SHA384, oids::SHA512, oids::SHAKE256].contains(digest),
            Level::L87 => [oids::SHA512, oids::SHAKE256].contains(digest),
        }
    }
}

/// Whether `signature` over `message` holds for the ML-DSA key in `spki`, made with `alg`: the
/// same parameter set for both, neither with parameters, every length exact.
pub(crate) fn holds(spki: &SubjectPublicKeyInfoOwned, alg: &AlgorithmIdentifierOwned, message: &[u8], signature: &[u8]) -> bool {
    let Some(level) = Level::of(&alg.oid) else { return false };
    if spki.algorithm.oid != alg.oid || spki.algorithm.parameters.is_some() || alg.parameters.is_some() {
        return false;
    }
    let Some(key) = spki.subject_public_key.as_bytes() else { return false };
    if key.len() != level.public_len() || signature.len() != level.signature_len() {
        return false;
    }
    crate::guard(false, || match level {
        Level::L44 => verify::<ml_dsa::MlDsa44>(key, message, signature),
        Level::L65 => verify::<ml_dsa::MlDsa65>(key, message, signature),
        Level::L87 => verify::<ml_dsa::MlDsa87>(key, message, signature),
    })
}

fn verify<P: ml_dsa::MlDsaParams>(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(encoded) = ml_dsa::EncodedVerifyingKey::<P>::try_from(key) else { return false };
    let Ok(signature) = ml_dsa::Signature::<P>::try_from(signature) else { return false };
    ml_dsa::VerifyingKey::<P>::decode(&encoded).verify_with_context(message, &[], &signature)
}

/// The parameter set and private key forms of `key` (PKCS #8 DER), when it's an ML-DSA one.
fn private(key: &[u8]) -> Result<(Level, PqPrivate<'_>), Error> {
    let unreadable = Error::Malformed("the private key can't be read");
    let info = pkcs8::PrivateKeyInfoRef::from_der(key).map_err(|_| unreadable.clone())?;
    let level = Level::of(&info.algorithm.oid).filter(|_| info.algorithm.parameters.is_none()).ok_or_else(|| unreadable.clone())?;
    let form = crate::key::pq_private(info.private_key.as_bytes(), SEED_LEN, level.expanded_len()).ok_or(unreadable)?;
    Ok((level, form))
}

/// The signing key `form` holds: made from its seed, which must give its expanded form when it
/// has both (RFC 9881 §8.2). An expanded key alone, which RFC 9881 §6 allows, isn't used:
/// `ml-dsa` reads one only through a deprecated call that can panic on a bad key, which the
/// browser can't catch; OpenSSL writes the seed unless told not to.
#[allow(deprecated)] // The expanded form, compared: RFC 9881 §6 still has it written.
fn signing_key<P: ml_dsa::MlDsaParams>(form: &PqPrivate<'_>) -> Result<ml_dsa::ExpandedSigningKey<P>, Error> {
    let seed = form.seed.ok_or_else(|| Error::Unsupported("an ML-DSA private key without its seed".into()))?;
    let seed = ml_dsa::Seed::try_from(seed).map_err(|_| Error::Malformed("the private key can't be read"))?;
    let key = ml_dsa::ExpandedSigningKey::<P>::from_seed(&seed);
    match form.expanded {
        Some(e) if key.to_expanded().as_slice() != e => Err(Error::Malformed("the private key's two forms aren't the same key")),
        _ => Ok(key),
    }
}

fn public<P: ml_dsa::MlDsaParams>(form: &PqPrivate<'_>) -> Result<Vec<u8>, Error> {
    signing_key::<P>(form).map(|k| k.verifying_key().encode().to_vec())
}

fn signed<P: ml_dsa::MlDsaParams, R: rand_core::CryptoRng + ?Sized>(form: &PqPrivate<'_>, message: &[u8], rng: &mut R) -> Result<Vec<u8>, Error> {
    let key = signing_key::<P>(form)?;
    key.sign_randomized(message, &[], rng).map(|s| s.encode().to_vec()).map_err(|_| Error::Malformed("the message can't be signed"))
}

/// The public key (its parameter set's identifier and its bytes) of the ML-DSA private key `key`
/// (PKCS #8 DER).
pub(crate) fn public_of(key: &[u8]) -> Result<(ObjectIdentifier, Vec<u8>), Error> {
    let (level, form) = private(key)?;
    let public = crate::guard(Err(Error::Malformed("the private key can't be read")), || match level {
        Level::L44 => public::<ml_dsa::MlDsa44>(&form),
        Level::L65 => public::<ml_dsa::MlDsa65>(&form),
        Level::L87 => public::<ml_dsa::MlDsa87>(&form),
    })?;
    Ok((level.oid(), public))
}

/// `message` signed with the ML-DSA private key `key` (PKCS #8 DER): pure ML-DSA, an empty
/// context, hedged with `rng`.
pub(crate) fn sign<R: rand_core::CryptoRng + ?Sized>(key: &[u8], message: &[u8], rng: &mut R) -> Result<Vec<u8>, Error> {
    let (level, form) = private(key)?;
    crate::guard(Err(Error::Malformed("the message can't be signed")), || match level {
        Level::L44 => signed::<ml_dsa::MlDsa44, R>(&form, message, rng),
        Level::L65 => signed::<ml_dsa::MlDsa65, R>(&form, message, rng),
        Level::L87 => signed::<ml_dsa::MlDsa87, R>(&form, message, rng),
    })
}
