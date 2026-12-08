// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! ML-DSA (FIPS 204), the post-quantum signature, as certificates (RFC 9881) and CMS (RFC 9882)
//! use it: "pure" ML-DSA, over the whole message with an empty context, never HashML-DSA. A
//! certificate's signature covers its `tbsCertificate`; a CMS one the DER of its signed
//! attributes, as for RSA and ECDSA, the content's digest among them.
//!
//! Hostile: the key and the signature come from a stranger's certificate and message. Each has
//! one length for each parameter set, checked before anything is read; the algorithm
//! identifiers have no parameters (RFC 9881 §2); the `ml-dsa` crate is called behind
//! [`crate::guard`].

use der::asn1::ObjectIdentifier;
use spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};

use crate::oids;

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
