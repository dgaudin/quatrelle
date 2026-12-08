// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One's own post-quantum keys, from `.p12` files OpenSSL 3.5 wrote (`pq-pat.p12`: ML-DSA-44,
//! `pq-pat-kem.p12`: ML-KEM-768, each key with its seed and its expanded form; `pq-pat-noseed.p12`:
//! the ML-DSA key expanded only), password `secret`: the ML-KEM one opens mail sent to it, the
//! ML-DSA one signs.

use super::ml_kem::{pkcs8, tlv};
use super::*;
use ::cms::content_info::ContentInfo;
use ::cms::signed_data::SignedData;
use der::Decode as _;

/// After the post-quantum test certificates were made (2026-12-08).
const PQ_NOW: i64 = 1_797_000_000;

fn pat(name: &str) -> Identity {
    read_p12(&data(name), "secret").unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn an_ml_kem_p12_opens_mail_sent_to_it() {
    let pat = pat("pq-pat-kem.p12");
    assert_eq!(pat.chain, [pem("pq-pat-kem.pem"), pem("pq-ca.pem")], "the certificate, then its authority");
    assert_eq!(cert::info(pat.certificate()).unwrap().key, "ML-KEM-768");
    let riley = riley();
    for cipher in [Cipher::Aes256Cbc, Cipher::Aes256Gcm] {
        let sealed = encrypt(BODY, &[pat.chain[0].clone(), riley.chain[0].clone()], cipher, &mut rng()).unwrap();
        assert_eq!(decrypt(&sealed, &pat, &mut rng()).unwrap().0, BODY);
        assert_eq!(decrypt(&sealed, &riley, &mut rng()).unwrap().0, BODY);
    }
    // It can't sign: it says so.
    assert_eq!(sign(BODY, &pat, PQ_NOW, &mut rng()), Err(Error::Unsupported("signing with this kind of key".into())));
}

/// What the ML-DSA key signs holds, chains to its authority, and is what RFC 9882 has: SHA-512,
/// id-ml-dsa-44 without parameters, the algorithms named in a protection attribute; hedged, two
/// signatures of the same thing at the same time differ.
#[test]
fn an_ml_dsa_p12_signs() {
    let pat = pat("pq-pat.p12");
    assert_eq!(pat.chain, [pem("pq-pat.pem"), pem("pq-ca.pem")]);
    let signature = sign(BODY, &pat, PQ_NOW, &mut rng()).unwrap();
    let (signed, content) = verify(&signature, Some(BODY)).unwrap();
    assert_eq!((signed.signer.as_slice(), content.as_slice()), (pat.chain[0].as_slice(), BODY));
    // Its root isn't sent: the reader has it or doesn't.
    assert_eq!(signed.certs, [pat.chain[0].clone()]);
    let problems = cert::check(&signed.signer, &signed.certs, &[pem("pq-ca.pem")], PQ_NOW, "pat@example.org").unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let sd: SignedData = ContentInfo::from_der(&signature).unwrap().content.decode_as().unwrap();
    let si = sd.signer_infos.0.iter().next().unwrap();
    assert_eq!((si.digest_alg.oid, si.signature_algorithm.oid), (oids::SHA512, oids::ML_DSA_44));
    assert!(si.signature_algorithm.parameters.is_none() && si.digest_alg.parameters.is_none());
    assert_eq!(si.signature.as_bytes().len(), 2420);
    let attrs = si.signed_attrs.as_ref().unwrap();
    assert!(attrs.iter().any(|a| a.oid == oids::CMS_ALGORITHM_PROTECTION));
    assert_ne!(signature, sign(BODY, &pat, PQ_NOW, &mut rng()).unwrap(), "hedged: fresh randomness each time");
}

/// An ML-DSA key kept without its seed isn't used: the file says why, rather than that it has
/// no key; a key that isn't the certificate's signs nothing.
#[test]
fn an_ml_dsa_key_that_cant_be_used_says_so() {
    assert_eq!(read_p12(&data("pq-pat-noseed.p12"), "secret"), Err(Error::Unsupported("an ML-DSA private key without its seed".into())));
    let mut other = pat("pq-pat.p12");
    other.key = pat("pq-pat-kem.p12").key;
    assert!(sign(BODY, &other, PQ_NOW, &mut rng()).is_err());
    let mut wrong = pat("pq-pat.p12");
    // Another ML-DSA-44 key (seed 0x55…), both forms, for Pat's certificate.
    let seed = [0x55; 32];
    let expanded = {
        #[allow(deprecated)]
        let k = ::ml_dsa::ExpandedSigningKey::<::ml_dsa::MlDsa44>::from_seed(&seed.into()).to_expanded();
        k.to_vec()
    };
    wrong.key = pkcs8(oids::ML_DSA_44, &tlv(0x30, &[tlv(0x04, &seed), tlv(0x04, &expanded)].concat()));
    assert_eq!(sign(BODY, &wrong, PQ_NOW, &mut rng()), Err(Error::Malformed("the private key doesn't go with the certificate")));
}

/// A key that only decrypts never takes the place of one that signs: kept beside it, for
/// reading, whichever came first and whichever is newer.
#[test]
fn a_decrypting_key_is_kept_beside_the_signing_one() {
    use crate::own::{Entry, Own, Taken};
    let (dsa, kem, riley) = (pem("pq-pat.pem"), pem("pq-pat-kem.pem"), pem("riley.pem"));
    assert!(cert::signs(&dsa) && cert::signs(&riley) && !cert::signs(&kem) && !cert::signs(b"junk"));
    assert!(!cert::newer(&kem, &dsa, PQ_NOW) && cert::newer(&dsa, &kem, PQ_NOW));
    // Riley's RSA certificate was issued before the ML-KEM one: it still signs.
    assert!(cert::newer(&riley, &kem, PQ_NOW) && !cert::newer(&kem, &riley, PQ_NOW));
    let entry = |name: &str| Entry { cert: pat(name).chain[0].clone(), p12: data(name) };
    let (signing, reading) = (entry("pq-pat.p12"), entry("pq-pat-kem.p12"));
    for first in [&signing, &reading] {
        let second = if first == &signing { &reading } else { &signing };
        let mut own = Own::default();
        assert_eq!(own.take(first.clone(), PQ_NOW).unwrap(), Taken::InUse);
        let taken = own.take(second.clone(), PQ_NOW).unwrap();
        assert_eq!(taken, if second == &reading { Taken::ForReading } else { Taken::InUse });
        assert_eq!((own.current.as_ref(), own.older.as_slice()), (Some(&signing), std::slice::from_ref(&reading)));
    }
}
