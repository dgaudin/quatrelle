// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! RSA keys too short to rely on: no part of a key under [`RSA_MIN_BITS`] is encrypted to, a
//! signature made with one is weak, and one under [`RSA_BROKEN_BELOW_BITS`] proves nothing; a
//! subkey is as short as the RSA primary key that vouches for it. The keys are made here, from a
//! seeded generator, for a made-up person.

use rand_chacha::rand_core::SeedableRng as _;

use super::*;

/// Sam's key: an RSA primary key of `bits` that signs, and an RSA subkey of `bits` that encrypts.
pub(super) fn sam(bits: u32) -> Unlocked {
    put_together(bits, true, &[(KeyType::Rsa(bits), false)])
}

/// Sam's key, put together by hand (rPGP's key builder makes none under 2048 bits): an RSA
/// primary key of `bits` that certifies, and signs when `signs`, and the subkeys `subs`, each of
/// its kind, signing (with its signature back over the primary key) or else encrypting.
fn put_together(bits: u32, signs: bool, subs: &[(KeyType, bool)]) -> Unlocked {
    use pgp::composed::{KeyDetails as Details, SignedSecretKey, SignedSecretSubKey};
    use pgp::packet::{Features, KeyFlags, PubKeyInner, PublicKey, PublicSubkey, SecretKey, SecretSubkey, UserId};
    use pgp::types::{KeyVersion, Password, PlainSecretParams, PublicParams, SecretParams, Timestamp};
    let mut rng = rand_chacha::ChaCha20Rng::seed_from_u64(u64::from(bits));
    let made = Timestamp::now();
    let part = |kind: &KeyType, rng: &mut rand_chacha::ChaCha20Rng| {
        let (public, secret) = match kind {
            KeyType::Rsa(bits) => {
                let secret = pgp::crypto::rsa::SecretKey::from(rsa::PrivateKey::new_unchecked(rng, *bits as usize).unwrap());
                (PublicParams::RSA((&secret).into()), SecretParams::Plain(PlainSecretParams::RSA(secret)))
            }
            other => other.generate(rng).unwrap(),
        };
        (PubKeyInner::new(KeyVersion::V4, kind.to_alg(), made, None, public).unwrap(), secret)
    };
    let (inner, secret) = part(&KeyType::Rsa(bits), &mut rng);
    let primary = SecretKey::new(PublicKey::from_inner(inner).unwrap(), secret).unwrap();
    let mut flags = KeyFlags::default();
    flags.set_certify(true);
    flags.set_sign(signs);
    let uid = UserId::from_str(Default::default(), "Sam Short <sam@short.example>").unwrap();
    let details = Details::new(
        Some(uid),
        Vec::new(),
        Vec::new(),
        flags,
        Features::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
    )
    .sign(&mut rng, &primary, primary.public_key(), &Password::empty())
    .unwrap();
    let mut subkeys = Vec::new();
    for (kind, sub_signs) in subs {
        let (inner, secret) = part(kind, &mut rng);
        let sub = SecretSubkey::new(PublicSubkey::from_inner(inner).unwrap(), secret).unwrap();
        let mut flags = KeyFlags::default();
        let back = if *sub_signs {
            flags.set_sign(true);
            Some(sub.sign_primary_key_binding(&mut rng, primary.public_key(), &Password::empty()).unwrap())
        } else {
            flags.set_encrypt_comms(true);
            flags.set_encrypt_storage(true);
            None
        };
        let binding = sub.public_key().sign(&mut rng, &primary, primary.public_key(), &Password::empty(), flags, back).unwrap();
        subkeys.push(SignedSecretSubKey::new(sub, vec![binding]));
    }
    let key = SignedSecretKey::new(primary, details, Vec::new(), subkeys);
    read_secret_key(&key.to_armored_bytes(Default::default()).unwrap(), "").unwrap()
}

/// Nothing is encrypted to an RSA key under 2048 bits, and why says how long it is: the key has
/// nothing else that encrypts. Before, mail went encrypted to it.
#[test]
fn nothing_is_encrypted_to_a_short_rsa_key() {
    assert_eq!((RSA_MIN_BITS, RSA_BROKEN_BELOW_BITS), (2048, 1024));
    for bits in [1024, 768] {
        let k = sam(bits);
        let info = info(&k.public).unwrap();
        assert!(!info.encrypts, "{bits} bits");
        assert_eq!(info.short_rsa, Some(bits as usize));
        assert_eq!(info.encryptable(NOW), Err(Problem::ShortKey(bits as usize)));
        let refused = encrypt(b"hello", &[&k.public], None, NOW, &mut rng()).unwrap_err();
        assert_eq!(refused, Error::ShortKey { who: "sam@short.example".into(), bits: bits as usize });
        assert_eq!(
            refused.to_string(),
            format!(
                "sam@short.example's key is {bits} bits, too short to keep the message private: ask them for a new key, or send without encryption"
            )
        );
    }
    // A key made here (X25519) and Bo's (RSA, GnuPG's) are encrypted to.
    let ana = unlocked("Ana <ana@posteo.example>");
    let bo = public_keys(&gnupg::testdata("bo.asc")).unwrap().remove(0);
    assert_eq!(info(&bo).unwrap().short_rsa, None);
    assert!(encrypt(b"hello", &[&ana.public, &bo], None, NOW, &mut rng()).is_ok());
}

/// A signature made with an RSA key of 1024 to 2047 bits holds and is weak, saying why; one
/// under 1024 bits proves nothing. Before, the first wasn't weak, and the other held.
#[test]
fn a_signature_by_a_short_rsa_key_is_weak_or_refused() {
    let k = sam(1024);
    let sig = sign(b"hello", &k.secret, NOW, &mut rng()).unwrap();
    assert_eq!(
        verify(b"hello", sig.as_bytes(), &[&k.public]).unwrap(),
        Check::Good { key: 0, at: Some(NOW), weak: vec![Weakness::ShortKey(1024)], until: None }
    );
    let k = sam(768);
    let sig = sign(b"hello", &k.secret, NOW, &mut rng()).unwrap();
    assert_eq!(verify(b"hello", sig.as_bytes(), &[&k.public]).unwrap(), Check::ShortKey(768));
    // Whatever it covers.
    assert_eq!(verify(b"changed", sig.as_bytes(), &[&k.public]).unwrap(), Check::ShortKey(768));
}

/// Found in the review: the RSA primary key that vouches for a key's subkeys wasn't measured, so
/// one of 1024 bits with an Ed25519 subkey that signs and an X25519 one that encrypts was
/// encrypted to, and its signatures held as strong; whoever breaks the primary key can bind a
/// subkey of their own. A subkey is as short as its primary key: the same as a short part.
#[test]
fn a_short_rsa_primary_key_weakens_its_subkeys() {
    let subs = [(KeyType::Ed25519Legacy, true), (KeyType::ECDH(ECCCurve::Curve25519Legacy), false)];
    let k = put_together(1024, false, &subs);
    let info = info(&k.public).unwrap();
    assert!(!info.encrypts);
    assert_eq!(info.short_rsa, Some(1024));
    assert_eq!(info.encryptable(NOW), Err(Problem::ShortKey(1024)));
    assert_eq!(encrypt(b"hello", &[&k.public], None, NOW, &mut rng()).unwrap_err(), Error::ShortKey { who: "sam@short.example".into(), bits: 1024 });
    let sig = sign(b"hello", &k.secret, NOW, &mut rng()).unwrap();
    assert_eq!(
        verify(b"hello", sig.as_bytes(), &[&k.public]).unwrap(),
        Check::Good { key: 0, at: Some(NOW), weak: vec![Weakness::ShortKey(1024)], until: None }
    );
    // Under 1024 bits, the subkey's signature proves nothing either.
    let k = put_together(768, false, &subs);
    let sig = sign(b"hello", &k.secret, NOW, &mut rng()).unwrap();
    assert!(!matches!(verify(b"hello", sig.as_bytes(), &[&k.public]).unwrap(), Check::Good { .. }));
}
