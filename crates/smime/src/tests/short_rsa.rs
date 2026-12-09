// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! RSA keys too short to rely on: nothing is encrypted to one under [`cert::RSA_MIN_BITS`], a
//! signature made with one is weak, and one under [`cert::RSA_BROKEN_BELOW_BITS`] doesn't hold;
//! an authority whose key is short vouches for nothing. A signature made over SHA-1 is weak too.
//! The keys are made here, from a seeded generator, for made-up people.

use super::*;
use crate::cert::Hash;
use der::{Decode as _, Encode as _};
use rand_chacha::rand_core::SeedableRng as _;
use rsa09::traits::PublicKeyParts as _;

/// A SHA-256 DigestInfo, before the digest (RFC 8017 §9.2).
const SHA256_INFO: [u8; 19] = [0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];

/// A SHA-1 DigestInfo, before the digest (RFC 8017 §9.2).
const SHA1_INFO: [u8; 15] = [0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14];

/// An RSA key of `bits`, the same every run.
fn rsa_key(bits: usize) -> rsa09::RsaPrivateKey {
    let mut rng = rand_chacha::ChaCha20Rng::seed_from_u64(bits as u64);
    let key = rsa09::RsaPrivateKey::new(&mut rng, bits).unwrap();
    assert_eq!(key.size() * 8, bits);
    key
}

fn rsa_sign(key: &rsa09::RsaPrivateKey, digest: &[u8]) -> Vec<u8> {
    key.sign(rsa09::Pkcs1v15Sign::new_unprefixed(), &[SHA256_INFO.as_slice(), digest].concat()).unwrap()
}

fn rsa_spki(key: &rsa09::RsaPrivateKey) -> spki::SubjectPublicKeyInfoOwned {
    use rsa09::pkcs1::EncodeRsaPublicKey as _;
    let public = key.to_public_key().to_pkcs1_der().unwrap();
    spki::SubjectPublicKeyInfoOwned {
        algorithm: spki::AlgorithmIdentifierOwned { oid: oids::RSA_ENCRYPTION, parameters: Some(der::Any::null()) },
        subject_public_key: der::asn1::BitString::from_bytes(public.as_bytes()).unwrap(),
    }
}

/// A key held in memory, of any length (the crate's own reads none under 1024 bits).
struct Short(rsa09::RsaPrivateKey);

impl crate::PrivateKey for Short {
    fn sign_sha256(&mut self, digest: &[u8]) -> Result<Vec<u8>, Error> {
        Ok(rsa_sign(&self.0, digest))
    }

    fn rsa_decrypt(&mut self, _: &[u8], _: Option<Hash>) -> Result<Vec<u8>, Error> {
        Err(Error::Decrypt)
    }

    fn ecdh(&mut self, _: &[u8]) -> Result<Vec<u8>, Error> {
        Err(Error::Decrypt)
    }
}

/// Who signs: an authority's key, RSA (of any length) or P-256.
enum Signer<'a> {
    Rsa(&'a rsa09::RsaPrivateKey),
    Ec(&'a p256::ecdsa::SigningKey),
}

/// A certificate for `subject` (`email` its address, when it has one) with the key `spki`,
/// issued by `issuer` with `by`'s key; an authority when `ca`.
fn certificate(subject: &str, email: Option<&str>, spki: spki::SubjectPublicKeyInfoOwned, issuer: &str, by: Signer<'_>, ca: bool) -> Vec<u8> {
    use x509_cert::ext::pkix::{BasicConstraints, SubjectAltName, name::GeneralName};
    let riley = x509_cert::Certificate::from_der(&riley().chain[0]).unwrap();
    let alg = match by {
        Signer::Rsa(_) => spki::AlgorithmIdentifierOwned { oid: oids::SHA256_WITH_RSA, parameters: Some(der::Any::null()) },
        Signer::Ec(_) => spki::AlgorithmIdentifierOwned { oid: oids::ECDSA_WITH_SHA256, parameters: None },
    };
    let mut extensions = Vec::new();
    if ca {
        let basic = BasicConstraints { ca: true, path_len_constraint: None }.to_der().unwrap();
        extensions.push(x509_cert::ext::Extension {
            extn_id: oids::BASIC_CONSTRAINTS,
            critical: true,
            extn_value: der::asn1::OctetString::new(basic).unwrap(),
        });
    }
    if let Some(email) = email {
        let san = SubjectAltName(vec![GeneralName::Rfc822Name(der::asn1::Ia5String::new(email).unwrap())]).to_der().unwrap();
        extensions.push(x509_cert::ext::Extension {
            extn_id: oids::SUBJECT_ALT_NAME,
            critical: false,
            extn_value: der::asn1::OctetString::new(san).unwrap(),
        });
    }
    let tbs = Tbs {
        version: x509_cert::Version::V3,
        serial_number: x509_cert::serial_number::SerialNumber::new(&[7]).unwrap(),
        signature: alg.clone(),
        issuer: issuer.parse().unwrap(),
        validity: *riley.tbs_certificate().validity(),
        subject: subject.parse().unwrap(),
        subject_public_key_info: spki,
        extensions: Some(extensions),
    }
    .to_der()
    .unwrap();
    let signature = match by {
        Signer::Rsa(k) => rsa_sign(k, &Hash::Sha256.digest(&tbs)),
        Signer::Ec(k) => {
            use signature::Signer as _;
            let s: p256::ecdsa::Signature = k.sign(&tbs);
            s.to_der().as_bytes().to_vec()
        }
    };
    let inner = [tbs, alg.to_der().unwrap(), der::asn1::BitString::from_bytes(&signature).unwrap().to_der().unwrap()].concat();
    der::Any::new(der::Tag::Sequence, inner).unwrap().to_der().unwrap()
}

/// Sam's certificate, with an RSA key of `bits`, issued by itself.
fn sam(key: &rsa09::RsaPrivateKey) -> Vec<u8> {
    certificate("CN=Sam Short", Some("sam@short.example"), rsa_spki(key), "CN=Sam Short", Signer::Rsa(key), false)
}

/// Mail isn't encrypted to an RSA key under 2048 bits: the refusal names whose key it is and how
/// long, not that it can't be read. Before, one of 1024 bits was encrypted to, and one shorter
/// was "a recipient's key can't be read".
#[test]
fn nothing_is_encrypted_to_a_short_rsa_key() {
    assert_eq!((cert::RSA_MIN_BITS, cert::RSA_BROKEN_BELOW_BITS), (2048, 1024));
    for bits in [1024, 768] {
        let cert = sam(&rsa_key(bits));
        assert_eq!(cert::info(&cert).unwrap().key, format!("RSA {bits}"), "its length shows, however short");
        assert_eq!(cert::rsa_key_bits(&cert), Some(bits));
        let refused = encrypt(BODY, &[cert, riley().chain[0].clone()], Cipher::Aes256Cbc, &mut rng()).unwrap_err();
        assert_eq!(refused, Error::ShortKey { who: "Sam Short".into(), bits });
        assert_eq!(
            refused.to_string(),
            format!(
                "Sam Short's key is {bits} bits, too short to keep the message private: ask them for a new certificate, or send without encryption"
            )
        );
    }
    assert_eq!(cert::rsa_key_bits(&riley().chain[0]), Some(2048));
    assert!(encrypt(BODY, &[riley().chain[0].clone()], Cipher::Aes256Cbc, &mut rng()).is_ok(), "2048 bits is long enough");
}

/// A signature made with an RSA key of 1024 to 2047 bits holds, and is weak, saying why; one
/// under 1024 bits doesn't hold (RSA-896 was factored in 2026). Before, the first wasn't weak,
/// and the others failed as a changed message.
#[test]
fn a_signature_by_a_short_rsa_key_is_weak_or_refused() {
    let key = rsa_key(1024);
    let cms = sign_with(BODY, &[sam(&key)], &mut Short(key), NOW).unwrap();
    let (signed, content) = verify(&cms, Some(BODY)).unwrap();
    assert_eq!(content, BODY);
    assert_eq!(signed.weak, vec![Weakness::ShortKey(1024)]);
    // Riley's is long enough, and over SHA-256.
    let (signed, _) = verify(&sign(BODY, &riley(), NOW, &mut rng()).unwrap(), Some(BODY)).unwrap();
    assert!(signed.weak.is_empty());
    for bits in [768, 512] {
        let key = rsa_key(bits);
        let cms = sign_with(BODY, &[sam(&key)], &mut Short(key), NOW).unwrap();
        assert_eq!(verify(&cms, Some(BODY)).unwrap_err(), Error::ShortSignature, "{bits} bits");
    }
}

/// An authority whose RSA key is under 2048 bits vouches for no one: the chain it signs is
/// untrusted, saying so; under 1024 bits its signature on the certificate doesn't hold at all.
#[test]
fn a_short_rsa_authority_vouches_for_nobody() {
    use p256::elliptic_curve::Generate as _;
    let leaf_key = p256::ecdsa::SigningKey::generate_from_rng(&mut rng());
    let leaf_spki = spki::SubjectPublicKeyInfoOwned {
        algorithm: spki::AlgorithmIdentifierOwned { oid: oids::EC_PUBLIC_KEY, parameters: Some(der::Any::encode_from(&oids::P256).unwrap()) },
        subject_public_key: der::asn1::BitString::from_bytes(leaf_key.verifying_key().to_sec1_point(false).as_bytes()).unwrap(),
    };
    for (bits, expected) in [(1024, vec![Problem::ShortIssuerKey(1024)]), (768, vec![Problem::UnknownIssuer])] {
        let ca_key = rsa_key(bits);
        let ca = certificate("CN=Short Root", None, rsa_spki(&ca_key), "CN=Short Root", Signer::Rsa(&ca_key), true);
        let leaf = certificate("CN=Sam Short", Some("sam@short.example"), leaf_spki.clone(), "CN=Short Root", Signer::Rsa(&ca_key), false);
        assert_eq!(cert::check(&leaf, &[], std::slice::from_ref(&ca), NOW, "sam@short.example").unwrap(), expected, "{bits} bits");
    }
    // The same chain under a P-256 root is trusted: what's refused is the short key.
    let root_key = p256::ecdsa::SigningKey::generate_from_rng(&mut rng());
    let root_spki = spki::SubjectPublicKeyInfoOwned {
        subject_public_key: der::asn1::BitString::from_bytes(root_key.verifying_key().to_sec1_point(false).as_bytes()).unwrap(),
        ..leaf_spki.clone()
    };
    let root = certificate("CN=Long Root", None, root_spki, "CN=Long Root", Signer::Ec(&root_key), true);
    let leaf = certificate("CN=Sam Short", Some("sam@short.example"), leaf_spki, "CN=Long Root", Signer::Ec(&root_key), false);
    assert_eq!(cert::check(&leaf, &[], &[root], NOW, "sam@short.example").unwrap(), Vec::new());
}

/// Found in the review: a signature whose content's digest is SHA-256 but which is itself made
/// over SHA-1 (`sha1WithRSAEncryption` over the signed attributes) held and wasn't said weak:
/// only the content's digest was looked at.
#[test]
fn a_signature_made_over_sha1_is_weak_whatever_the_contents_digest() {
    use cms::content_info::ContentInfo;
    use cms::signed_data::{SignedData, SignerInfos};
    let key = rsa_key(1024);
    let cms = sign_with(BODY, &[sam(&key)], &mut Short(key.clone()), NOW).unwrap();
    let mut info = ContentInfo::from_der(&cms).unwrap();
    let mut sd: SignedData = info.content.decode_as().unwrap();
    let mut sis = sd.signer_infos.0.into_vec();
    let si = sis.first_mut().unwrap();
    si.signature_algorithm = spki::AlgorithmIdentifierOwned { oid: oids::SHA1_WITH_RSA, parameters: Some(der::Any::null()) };
    let attrs = si.signed_attrs.as_ref().unwrap().to_der().unwrap();
    let signed_over = [SHA1_INFO.as_slice(), &Hash::Sha1.digest(&attrs)].concat();
    si.signature = der::asn1::OctetString::new(key.sign(rsa09::Pkcs1v15Sign::new_unprefixed(), &signed_over).unwrap()).unwrap();
    sd.signer_infos = SignerInfos(der::asn1::SetOfVec::try_from(sis).unwrap());
    info.content = der::Any::encode_from(&sd).unwrap();
    let (signed, content) = verify(&info.to_der().unwrap(), Some(BODY)).unwrap();
    assert_eq!(content, BODY);
    assert_eq!(signed.weak, vec![Weakness::Sha1, Weakness::ShortKey(1024)]);
}
