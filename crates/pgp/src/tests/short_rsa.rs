// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! RSA keys too short to rely on: no part of a key under [`RSA_MIN_BITS`] is encrypted to, a
//! signature made with one is weak, and one under [`RSA_BROKEN_BELOW_BITS`] proves nothing. The
//! keys are made here, from a seeded generator, for a made-up person.

use rand_chacha::rand_core::SeedableRng as _;

use super::*;

/// Sam's key: an RSA primary key of `bits` that signs, and an RSA subkey of `bits` that encrypts,
/// put together by hand (rPGP's key builder makes none under 2048 bits).
fn sam(bits: u32) -> Unlocked {
    use pgp::composed::{KeyDetails as Details, SignedSecretKey, SignedSecretSubKey};
    use pgp::packet::{Features, KeyFlags, PubKeyInner, PublicKey, PublicSubkey, SecretKey, SecretSubkey, UserId};
    use pgp::types::{KeyVersion, Password, Timestamp};
    let mut rng = rand_chacha::ChaCha20Rng::seed_from_u64(u64::from(bits));
    let made = Timestamp::now();
    let rsa = |rng: &mut rand_chacha::ChaCha20Rng| {
        let (public, secret) = KeyType::Rsa(bits).generate(rng).unwrap();
        (PubKeyInner::new(KeyVersion::V4, KeyType::Rsa(bits).to_alg(), made, None, public).unwrap(), secret)
    };
    let (inner, secret) = rsa(&mut rng);
    let primary = SecretKey::new(PublicKey::from_inner(inner).unwrap(), secret).unwrap();
    let mut flags = KeyFlags::default();
    flags.set_certify(true);
    flags.set_sign(true);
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
    let (inner, secret) = rsa(&mut rng);
    let sub = SecretSubkey::new(PublicSubkey::from_inner(inner).unwrap(), secret).unwrap();
    let mut flags = KeyFlags::default();
    flags.set_encrypt_comms(true);
    flags.set_encrypt_storage(true);
    let binding = sub.public_key().sign(&mut rng, &primary, primary.public_key(), &Password::empty(), flags, None).unwrap();
    let key = SignedSecretKey::new(primary, details, Vec::new(), vec![SignedSecretSubKey::new(sub, vec![binding])]);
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
