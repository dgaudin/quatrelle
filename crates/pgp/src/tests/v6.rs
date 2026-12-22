// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! RFC 9580's version 6 keys, which can come with mail already: known by their fingerprint's
//! first 64 bits (§ 5.5.4.3), signing with signatures that name them by fingerprint only
//! (§ 5.2.3.12). A version 5 key (LibrePGP's) is refused as one that can't be read. Its curves,
//! and NIST's, sign with the digest each needs.

use pgp::composed::{Deserializable as _, DetachedSignature};
use pgp::crypto::hash::HashAlgorithm;
use pgp::packet::SignatureVersion;
use pgp::types::KeyVersion;

use super::*;

/// A version 6 key made here for `uid`: `primary` signs, `sub` encrypts.
fn v6(uid: &str, primary: KeyType, sub: KeyType) -> Unlocked {
    let sub = SubkeyParamsBuilder::default().version(KeyVersion::V6).key_type(sub).can_encrypt(EncryptionCaps::All).build().unwrap();
    let params = SecretKeyParamsBuilder::default()
        .version(KeyVersion::V6)
        .key_type(primary)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id(uid.into())
        .subkeys(vec![sub])
        .build()
        .unwrap();
    read_secret_key(&params.generate(&mut rng()).unwrap().to_bytes().unwrap(), "").unwrap()
}

/// Vera's key (a made-up person): Ed25519 signs, X25519 encrypts.
fn vera() -> Unlocked {
    v6("Vera Six <vera@example.org>", KeyType::Ed25519, KeyType::X25519)
}

/// Writes `testdata/vera-v6.asc`, the public part of a key made as [`vera`] is, which the engine's
/// tests read (they can't make one).
#[test]
#[ignore]
fn write_vera() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/vera-v6.asc");
    std::fs::write(path, armored_public(&vera().public).unwrap()).unwrap();
}

/// A version 6 key's ID is its fingerprint's first 16 hex digits; a version 4 key's stays its
/// last. Before, both were the last.
#[test]
fn a_version_6_key_is_known_by_its_fingerprint_s_head() {
    let vera = vera();
    let fp = vera.info.fingerprint.clone();
    assert_eq!(fp.len(), 64, "{fp}");
    assert_eq!(vera.info.key_id, fp[..16]);
    assert_eq!(info(&vera.public).unwrap().key_id, fp[..16]);
    let file = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/vera-v6.asc")).unwrap();
    let kept = info(&public_keys(&file).unwrap()[0]).unwrap();
    assert_eq!(kept.key_id, kept.fingerprint[..16]);
    let ana = unlocked("Ana <ana@example.org>");
    assert_eq!(ana.info.key_id, ana.info.fingerprint[24..]);
}

/// A signature made with a version 6 key is a version 6 one naming its maker by fingerprint, with
/// no issuer key ID; checked without the key, the ID it says is the key's. Before, it carried an
/// issuer key ID, and said the fingerprint's tail.
#[test]
fn a_version_6_signature_names_its_maker_by_fingerprint_only() {
    let vera = vera();
    let sig = sign(b"hello", &vera.secret, NOW, &mut rng()).unwrap();
    let read = DetachedSignature::from_string(&sig).unwrap().0.signature;
    assert_eq!(read.version(), SignatureVersion::V6);
    assert!(read.issuer_key_id().is_empty(), "{:?}", read.issuer_key_id());
    let named: Vec<String> = read.issuer_fingerprint().iter().map(|f| format!("{f:X}")).collect();
    assert_eq!(named, std::slice::from_ref(&vera.info.fingerprint));
    let good = verify(b"hello", sig.as_bytes(), &[&vera.public]).unwrap();
    assert!(matches!(good, Check::Good { key: 0, at: Some(NOW), ref weak, .. } if weak.is_empty()), "{good:?}");
    assert_eq!(verify(b"changed", sig.as_bytes(), &[&vera.public]).unwrap(), Check::Bad);
    let bo = unlocked("Bo <bo@example.org>");
    assert_eq!(verify(b"hello", sig.as_bytes(), &[&bo.public]).unwrap(), Check::Unknown(vera.info.fingerprint[..16].to_string()));
}

/// Mail signed with a version 6 key, encrypted to it and to a version 4 one: each opens it, the
/// signature holding with the key, and naming the key's ID without it. Before, the ID was the
/// fingerprint's tail.
#[test]
fn mail_signed_and_encrypted_with_a_version_6_key() {
    let (vera, bo) = (vera(), unlocked("Bo <bo@example.org>"));
    let sealed = encrypt(b"hello", &[&vera.public, &bo.public], Some(&vera.secret), NOW, &mut rng()).unwrap();
    let got = decrypt(sealed.as_bytes(), &[&bo.secret], &[&vera.public]).unwrap();
    assert_eq!(got.data, b"hello");
    assert!(matches!(got.check, Some(Check::Good { key: 0, .. })), "{:?}", got.check);
    let got = decrypt(sealed.as_bytes(), &[&vera.secret], &[&bo.public]).unwrap();
    assert_eq!(got.check, Some(Check::Unknown(vera.info.fingerprint[..16].to_string())));
}

/// A version 5 key (LibrePGP's), which rPGP has no key ID for (it panics asked one), is refused
/// as one that can't be read. It was before too: rPGP doesn't read them.
#[test]
fn a_version_5_key_is_refused() {
    let mut body = vec![5];
    body.extend_from_slice(&1_800_000_000u32.to_be_bytes());
    body.push(27); // Ed25519
    body.extend_from_slice(&32u32.to_be_bytes());
    body.extend_from_slice(&[9; 32]);
    let mut key = vec![0xC0 | 6, u8::try_from(body.len()).unwrap()];
    key.extend_from_slice(&body);
    assert!(public_keys(&key).unwrap_or_default().is_empty());
    assert!(info(&key).is_err());
}

/// An Ed448 key signs with SHA-512, the digest it needs (at least 512 bits), alone and inside mail
/// it encrypts; an ECDSA key with one as long as its curve (SHA-384 for P-384, SHA-512 for P-521).
/// Ed25519 keys, version 4 or 6, keep SHA-256. Before, none of the first three could sign.
#[test]
fn each_key_signs_with_the_digest_it_needs() {
    let digest = |sig: &str| DetachedSignature::from_string(sig).unwrap().0.signature.hash_alg();
    let tess = v6("Tess Huit <tess@example.org>", KeyType::Ed448, KeyType::X448);
    let sig = sign(b"hello", &tess.secret, NOW, &mut rng()).unwrap();
    assert_eq!(digest(&sig), Some(HashAlgorithm::Sha512));
    let good = verify(b"hello", sig.as_bytes(), &[&tess.public]).unwrap();
    assert!(matches!(good, Check::Good { key: 0, .. }), "{good:?}");
    let sealed = encrypt(b"hello", &[&tess.public], Some(&tess.secret), NOW, &mut rng()).unwrap();
    let got = decrypt(sealed.as_bytes(), &[&tess.secret], &[&tess.public]).unwrap();
    assert!(matches!(got.check, Some(Check::Good { key: 0, .. })), "{:?}", got.check);
    let ecdsa = |curve| {
        let params = SecretKeyParamsBuilder::default()
            .key_type(KeyType::ECDSA(curve))
            .can_certify(true)
            .can_sign(true)
            .primary_user_id("Nia Est <nia@example.org>".into())
            .build()
            .unwrap();
        read_secret_key(&params.generate(&mut rng()).unwrap().to_bytes().unwrap(), "").unwrap()
    };
    let keys = [
        (ecdsa(ECCCurve::P384), HashAlgorithm::Sha384),
        (ecdsa(ECCCurve::P521), HashAlgorithm::Sha512),
        (ecdsa(ECCCurve::P256), HashAlgorithm::Sha256),
        (vera(), HashAlgorithm::Sha256),
        (unlocked("Ana <ana@example.org>"), HashAlgorithm::Sha256),
    ];
    for (key, want) in keys {
        let sig = sign(b"hello", &key.secret, NOW, &mut rng()).unwrap_or_else(|e| panic!("{}: {e:?}", key.info.algorithm));
        assert_eq!(digest(&sig), Some(want), "{}", key.info.algorithm);
        let good = verify(b"hello", sig.as_bytes(), &[&key.public]).unwrap();
        assert!(matches!(good, Check::Good { key: 0, .. }), "{}: {good:?}", key.info.algorithm);
    }
}
