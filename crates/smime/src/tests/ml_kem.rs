// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! ML-KEM recipients (KEMRecipientInfo, RFC 9629; ML-KEM in CMS, RFC 9936): certificates for
//! ML-KEM keys issued in the test by an ML-DSA authority, mail for them next to RSA recipients,
//! RFC 9936's own example (`kem-rfc9936.der`, its Appendix C), and what a stranger can change.
#![allow(deprecated)] // ML-KEM's expanded private keys: RFC 9935 §6 still has them read.

use super::ml_dsa::{Dsa, issue};
use super::*;
use ::cms::content_info::{CmsVersion, ContentInfo};
use ::cms::enveloped_data::{EnvelopedData, OtherRecipientInfo, RecipientIdentifier, RecipientInfo, RecipientInfos};
use ::cms::kemri::{CmsOriForKemOtherInfo, KemRecipientInfo};
use ::ml_kem::{Encapsulate as _, ExpandedKeyEncoding as _, KeyExport as _, MlKem512, MlKem768, MlKem1024};
use aes_kw::KeyInit as _;
use der::asn1::{BitString, ObjectIdentifier, OctetString, SetOfVec};
use der::{Decode as _, Encode as _};
use spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};
use x509_cert::ext::pkix::{KeyUsage, KeyUsages, SubjectKeyIdentifier};

const AUTHORITY: &str = "CN=PQ Test Authority";

/// DER: a tag, its length, its content.
pub(super) fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let n = content.len();
    let mut out = vec![tag];
    match n {
        0..0x80 => out.push(n as u8),
        0x80..0x100 => out.extend([0x81, n as u8]),
        _ => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    out.extend_from_slice(content);
    out
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn alg(oid: ObjectIdentifier) -> AlgorithmIdentifierOwned {
    AlgorithmIdentifierOwned { oid, parameters: None }
}

/// A PKCS #8 private key of the kind `oid`, its `privateKey` `private_key`.
pub(super) fn pkcs8(oid: ObjectIdentifier, private_key: &[u8]) -> Vec<u8> {
    tlv(0x30, &[vec![2, 1, 0], alg(oid).to_der().unwrap(), tlv(0x04, private_key)].concat())
}

fn spki_of(oid: ObjectIdentifier, key: &[u8]) -> SubjectPublicKeyInfoOwned {
    SubjectPublicKeyInfoOwned { algorithm: alg(oid), subject_public_key: BitString::from_bytes(key).unwrap() }
}

/// The three ways PKCS #8 holds an ML-KEM private key (RFC 9935 §6).
#[derive(Clone, Copy, Debug)]
enum Form {
    Seed,
    Expanded,
    Both,
}

/// An ML-KEM test key, made from its seed.
#[derive(Clone)]
struct Kem {
    oid: ObjectIdentifier,
    seed: Vec<u8>,
    public: Vec<u8>,
    expanded: Vec<u8>,
}

impl Kem {
    fn from_seed(level: u16, seed: [u8; 64]) -> Kem {
        macro_rules! halves {
            ($p:ty) => {{
                let key = ::ml_kem::DecapsulationKey::<$p>::from_seed(::ml_kem::Seed::from(seed));
                (key.encapsulation_key().to_bytes().to_vec(), key.to_expanded_bytes().to_vec())
            }};
        }
        let (oid, (public, expanded)) = match level {
            512 => (oids::ML_KEM_512, halves!(MlKem512)),
            768 => (oids::ML_KEM_768, halves!(MlKem768)),
            _ => (oids::ML_KEM_1024, halves!(MlKem1024)),
        };
        Kem { oid, seed: seed.to_vec(), public, expanded }
    }

    fn new(level: u16, n: u8) -> Kem {
        Kem::from_seed(level, [n; 64])
    }

    fn spki(&self) -> SubjectPublicKeyInfoOwned {
        spki_of(self.oid, &self.public)
    }

    fn pkcs8(&self, form: Form) -> Vec<u8> {
        let inner = match form {
            Form::Seed => tlv(0x80, &self.seed),
            Form::Expanded => tlv(0x04, &self.expanded),
            Form::Both => tlv(0x30, &[tlv(0x04, &self.seed), tlv(0x04, &self.expanded)].concat()),
        };
        pkcs8(self.oid, &inner)
    }
}

fn encrypts_keys() -> Option<KeyUsage> {
    Some(KeyUsage(KeyUsages::KeyEncipherment.into()))
}

/// Kim's ML-KEM key at `level` and its certificate, from a test authority.
fn kim(level: u16) -> (Kem, Vec<u8>) {
    let kem = Kem::new(level, 7);
    let cert = issue("CN=Kim Quantum", Some("kim@example.com"), kem.spki(), AUTHORITY, &Dsa::new(65, 9), false, encrypts_keys());
    (kem, cert)
}

fn envelope(sealed: &[u8]) -> EnvelopedData {
    ContentInfo::from_der(sealed).unwrap().content.decode_as().unwrap()
}

fn kem_infos(ed: &EnvelopedData) -> Vec<KemRecipientInfo> {
    let oris = ed.recip_infos.0.iter().filter_map(|r| match r {
        RecipientInfo::Ori(o) => Some(o),
        _ => None,
    });
    oris.map(|o| {
        assert_eq!(o.ori_type, oids::ORI_KEM);
        o.ori_value.decode_as().unwrap()
    })
    .collect()
}

fn ori(info: &KemRecipientInfo) -> RecipientInfo {
    RecipientInfo::Ori(OtherRecipientInfo { ori_type: oids::ORI_KEM, ori_value: der::Any::encode_from(info).unwrap() })
}

/// `ed` as a whole message again, its recipient infos changed by `f`.
fn sealed_with(ed: &EnvelopedData, f: impl FnOnce(Vec<RecipientInfo>) -> Vec<RecipientInfo>) -> Vec<u8> {
    let mut ed = ed.clone();
    ed.recip_infos = RecipientInfos(SetOfVec::try_from(f(ed.recip_infos.0.clone().into_vec())).unwrap());
    ContentInfo { content_type: oids::ENVELOPED_DATA, content: der::Any::encode_from(&ed).unwrap() }.to_der().unwrap()
}

/// `ed` with each KEMRecipientInfo changed by `f`.
fn kem_changed(ed: &EnvelopedData, f: impl Fn(&mut KemRecipientInfo)) -> Vec<u8> {
    let each = |r| match r {
        RecipientInfo::Ori(o) => {
            let mut info: KemRecipientInfo = o.ori_value.decode_as().unwrap();
            f(&mut info);
            ori(&info)
        }
        other => other,
    };
    sealed_with(ed, |infos| infos.into_iter().map(each).collect())
}

/// RFC 9936 Appendix C: Bob's ML-KEM-512 key (its seed 00…3F) opens Alice's message, which names
/// him by key identifier, with HKDF-SHA256, the AES-128 wrap and AES-128-GCM.
#[test]
fn rfc_9936s_example_decrypts() {
    let kem = Kem::from_seed(512, core::array::from_fn(|i| i as u8));
    let written = "-----BEGIN PRIVATE KEY-----\nMFQCAQAwCwYJYIZIAWUDBAQBBEKAQAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZ\n\
                   GhscHR4fICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=\n-----END PRIVATE KEY-----\n";
    assert_eq!(kem.pkcs8(Form::Seed), der::pem::decode_vec(written.as_bytes()).unwrap().1, "the example's key");
    let bob = issue("CN=Bob", Some("bob@example.com"), kem.spki(), AUTHORITY, &Dsa::new(65, 9), false, None);
    let me = cert::parse(&bob).unwrap();
    assert_eq!(sign::key_id(&me).unwrap(), hex("599788C37AED400EE405D1B2A3366AB17D824A51"), "the example's key identifier");
    let example = data("kem-rfc9936.der");
    assert!(addressed_to(&example, &bob));
    assert!(!addressed_to(&example, &kim(512).1));
    for form in [Form::Seed, Form::Expanded, Form::Both] {
        let id = Identity { key: kem.pkcs8(form), chain: vec![bob.clone()] };
        assert_eq!(decrypt(&example, &id, &mut rng()).unwrap(), (b"Hello, world!".to_vec(), true), "{form:?}");
    }
}

/// Mail to an ML-KEM key and an RSA key: each opens it, with each of the three forms of the
/// ML-KEM key, CBC or GCM; what it says is RFC 9936's choice for the level.
#[test]
fn mail_for_an_ml_kem_key_and_an_rsa_key_opens_for_each() {
    let riley = riley();
    for level in [512, 768, 1024] {
        let (kem, kim) = kim(level);
        for cipher in [Cipher::Aes256Cbc, Cipher::Aes256Gcm] {
            let sealed = encrypt(BODY, &[kim.clone(), riley.chain[0].clone()], cipher, &mut rng()).unwrap();
            for form in [Form::Seed, Form::Expanded, Form::Both] {
                let id = Identity { key: kem.pkcs8(form), chain: vec![kim.clone()] };
                let opened = decrypt(&sealed, &id, &mut rng()).unwrap();
                assert_eq!(opened, (BODY.to_vec(), cipher == Cipher::Aes256Gcm), "ML-KEM-{level}, {form:?}");
            }
            assert_eq!(decrypt(&sealed, &riley, &mut rng()).unwrap().0, BODY, "Riley (RSA) next to ML-KEM-{level}");
            assert!(addressed_to(&sealed, &kim) && addressed_to(&sealed, &riley.chain[0]));
        }
        let ed = envelope(&encrypt(BODY, &[kim.clone(), riley.chain[0].clone()], Cipher::Aes256Cbc, &mut rng()).unwrap());
        assert_eq!(ed.version, CmsVersion::V3, "an OtherRecipientInfo makes it version 3 (RFC 5652 §6.1)");
        let infos = kem_infos(&ed);
        let [info] = infos.as_slice() else { panic!("one KEMRecipientInfo, for Kim") };
        assert_eq!((info.version, &info.kem, &info.kdf, &info.ukm), (CmsVersion::V0, &alg(kem.oid), &alg(oids::HKDF_SHA256), &None));
        let wrap = if level == 512 { (alg(oids::AES128_WRAP), 16) } else { (alg(oids::AES256_WRAP), 32) };
        assert_eq!((info.wrap.clone(), info.kek_length), wrap, "ML-KEM-{level}");
        assert!(matches!(info.rid, RecipientIdentifier::IssuerAndSerialNumber(_)));
        assert_eq!(info.encrypted_key.as_bytes().len(), 40, "a 32-byte content key, wrapped");
    }
    // Mail for one isn't for the other.
    let (kem, kim) = kim(768);
    let for_kim = encrypt(BODY, std::slice::from_ref(&kim), Cipher::Aes256Cbc, &mut rng()).unwrap();
    assert_eq!(decrypt(&for_kim, &riley, &mut rng()), Err(Error::Decrypt));
    let for_riley = encrypt(BODY, &[riley.chain[0].clone()], Cipher::Aes256Cbc, &mut rng()).unwrap();
    let id = Identity { key: kem.pkcs8(Form::Seed), chain: vec![kim.clone()] };
    assert_eq!(decrypt(&for_riley, &id, &mut rng()), Err(Error::Decrypt));
    assert!(!addressed_to(&for_riley, &kim) && !addressed_to(&for_kim, &riley.chain[0]));
    // Another ML-KEM key, for the same certificate, opens nothing.
    let other = Identity { key: Kem::new(768, 8).pkcs8(Form::Seed), chain: vec![kim] };
    assert_eq!(decrypt(&for_kim, &other, &mut rng()), Err(Error::Decrypt));
}

/// The choices RFC 9629 leaves to the sender, made another way than Quatrelle's and written here
/// without its code: the recipient named by key identifier, keying material (`ukm`), HKDF with
/// SHA-512, the AES-192 wrap.
#[test]
fn a_kem_recipient_info_written_another_way_opens() {
    let riley = riley();
    let (kem, kim) = kim(1024);
    let id = Identity { key: kem.pkcs8(Form::Seed), chain: vec![kim.clone()] };
    let ed = envelope(&encrypt(BODY, &[kim.clone(), riley.chain[0].clone()], Cipher::Aes256Cbc, &mut rng()).unwrap());
    // The content key, from Quatrelle's own copy for Kim.
    let me = cert::parse(&kim).unwrap();
    let ours = ed.recip_infos.0.iter().find_map(|r| if let RecipientInfo::Ori(o) = r { Some(o.clone()) } else { None }).unwrap();
    let cek = crate::kemri::content_key(&ours, &me, &mut key::Software { key: &id.key, rng: &mut rng() }).unwrap().unwrap();
    // A secret encapsulated to Kim's key, the key-encryption key derived from it, the content key
    // wrapped with it.
    let ek = ::ml_kem::EncapsulationKey::<MlKem1024>::new(&kem.public.as_slice().try_into().unwrap()).unwrap();
    let (ct, secret) = ek.encapsulate_with_rng(&mut rng());
    let ukm = OctetString::new(b"keying material for Kim".to_vec()).unwrap();
    let other_info = CmsOriForKemOtherInfo { wrap: alg(oids::AES192_WRAP), kek_length: 24, ukm: Some(ukm.clone()) };
    let mut kek = [0u8; 24];
    hkdf::Hkdf::<sha2::Sha512>::new(None, &secret).expand(&other_info.to_der().unwrap(), &mut kek).unwrap();
    let mut wrapped = [0u8; 40];
    aes_kw::KwAes192::new_from_slice(&kek).unwrap().wrap_key(&cek, &mut wrapped).unwrap();
    let theirs = KemRecipientInfo {
        version: CmsVersion::V0,
        rid: RecipientIdentifier::SubjectKeyIdentifier(SubjectKeyIdentifier(OctetString::new(sign::key_id(&me).unwrap()).unwrap())),
        kem: alg(kem.oid),
        kem_ct: OctetString::new(ct.to_vec()).unwrap(),
        kdf: alg(oids::HKDF_SHA512),
        kek_length: 24,
        ukm: Some(ukm),
        wrap: alg(oids::AES192_WRAP),
        encrypted_key: OctetString::new(wrapped.to_vec()).unwrap(),
    };
    let sealed = sealed_with(&ed, |infos| infos.into_iter().map(|r| if matches!(r, RecipientInfo::Ori(_)) { ori(&theirs) } else { r }).collect());
    assert!(addressed_to(&sealed, &kim));
    assert_eq!(decrypt(&sealed, &id, &mut rng()).unwrap().0, BODY);
    assert_eq!(decrypt(&sealed, &riley, &mut rng()).unwrap().0, BODY);
    // The keying material is part of the derivation: without it, the same copy opens nothing.
    let without = kem_changed(&envelope(&sealed), |i| i.ukm = None);
    assert_eq!(decrypt(&without, &id, &mut rng()), Err(Error::Decrypt));
}

/// What a stranger can change in a KEMRecipientInfo opens nothing, and panics nowhere: a
/// ciphertext cut, lengthened, emptied or changed (ML-KEM's implicit rejection gives a secret
/// that unwraps nothing), the wrapped key, the level, the derivation, the lengths.
#[test]
fn a_cut_or_changed_ml_kem_copy_opens_nothing() {
    for level in [512, 768, 1024] {
        let (kem, kim) = kim(level);
        let id = Identity { key: kem.pkcs8(Form::Seed), chain: vec![kim.clone()] };
        let ed = envelope(&encrypt(BODY, std::slice::from_ref(&kim), Cipher::Aes256Cbc, &mut rng()).unwrap());
        let opened = |f: &dyn Fn(&mut KemRecipientInfo)| decrypt(&kem_changed(&ed, f), &id, &mut rng());
        assert_eq!(opened(&|_| {}), Ok((BODY.to_vec(), false)), "written again unchanged, it opens");
        let ct = |i: &KemRecipientInfo| i.kem_ct.as_bytes().to_vec();
        let other_level = if level == 768 { oids::ML_KEM_1024 } else { oids::ML_KEM_768 };
        let cases: [(&str, &dyn Fn(&mut KemRecipientInfo)); 12] = [
            ("a byte short", &|i| i.kem_ct = OctetString::new(&ct(i)[1..]).unwrap()),
            ("a byte long", &|i| i.kem_ct = OctetString::new([ct(i), vec![0]].concat()).unwrap()),
            ("empty", &|i| i.kem_ct = OctetString::new(Vec::new()).unwrap()),
            ("a bit changed", &|i| {
                i.kem_ct = OctetString::new(ct(i).iter().enumerate().map(|(n, b)| if n == 100 { b ^ 1 } else { *b }).collect::<Vec<_>>()).unwrap()
            }),
            ("the wrapped key changed", &|i| {
                i.encrypted_key = OctetString::new(i.encrypted_key.as_bytes().iter().map(|b| b ^ 1).collect::<Vec<_>>()).unwrap()
            }),
            ("another level", &|i| i.kem = alg(other_level)),
            ("parameters", &|i| i.kem.parameters = Some(der::Any::null())),
            ("a key length the wrap doesn't take", &|i| i.kek_length = 24),
            ("a key length past HKDF's", &|i| i.kek_length = u16::MAX),
            ("an unknown derivation", &|i| i.kdf = alg(oids::SHA256)),
            ("version 1", &|i| i.version = CmsVersion::V1),
            ("keying material the sender didn't use", &|i| i.ukm = Some(OctetString::new(b"more".to_vec()).unwrap())),
        ];
        for (what, change) in cases {
            assert_eq!(opened(change), Err(Error::Decrypt), "ML-KEM-{level}: {what}");
        }
    }
}

/// A key that counts its decapsulations and opens nothing.
struct Counting(usize);

impl PrivateKey for Counting {
    fn sign_sha256(&mut self, _: &[u8]) -> Result<Vec<u8>, Error> {
        Err(Error::Decrypt)
    }
    fn rsa_decrypt(&mut self, _: &[u8], _: Option<cert::Hash>) -> Result<Vec<u8>, Error> {
        Err(Error::Decrypt)
    }
    fn ecdh(&mut self, _: &[u8]) -> Result<Vec<u8>, Error> {
        Err(Error::Decrypt)
    }
    fn decapsulate(&mut self, _: &[u8]) -> Result<Vec<u8>, Error> {
        self.0 += 1;
        Ok(vec![0; 32])
    }
}

/// A message with a hundred copies for one key makes it decapsulate a few times, not a hundred
/// (a card's key would ask for each).
#[test]
fn a_message_cant_make_a_key_decapsulate_without_end() {
    let (_, kim) = kim(768);
    let ed = envelope(&encrypt(BODY, std::slice::from_ref(&kim), Cipher::Aes256Cbc, &mut rng()).unwrap());
    let ours = kem_infos(&ed).remove(0);
    let copies = (0..100u8).map(|n| {
        let mut info = ours.clone();
        info.encrypted_key = OctetString::new([&[n][..], info.encrypted_key.as_bytes()].concat()).unwrap();
        ori(&info)
    });
    let sealed = sealed_with(&ed, |_| copies.collect());
    let mut key = Counting(0);
    assert_eq!(decrypt_with(&sealed, &kim, &mut key), Err(Error::Decrypt));
    assert_eq!(key.0, crate::kemri::TRIED_MAX);
}

/// FIPS 203's sizes, each level its own: public keys, ciphertexts, expanded private keys; a
/// certificate whose key is a byte off isn't encrypted to.
#[test]
fn ml_kem_keys_and_ciphertexts_have_one_length_each() {
    for (level, public, ciphertext, expanded) in [(512, 800, 768, 1632), (768, 1184, 1088, 2400), (1024, 1568, 1568, 3168)] {
        let (kem, kim) = kim(level);
        assert_eq!((kem.seed.len(), kem.public.len(), kem.expanded.len()), (64, public, expanded), "ML-KEM-{level}");
        let ed = envelope(&encrypt(BODY, std::slice::from_ref(&kim), Cipher::Aes256Cbc, &mut rng()).unwrap());
        assert_eq!(kem_infos(&ed)[0].kem_ct.as_bytes().len(), ciphertext, "ML-KEM-{level}");
        assert_eq!(cert::info(&kim).unwrap().key, format!("ML-KEM-{level}"));
        let short = &kem.public[..public - 1];
        let long = [kem.public.clone(), vec![0]].concat();
        for key in [short, &long[..]] {
            let cert = issue("CN=Kim Quantum", None, spki_of(kem.oid, key), AUTHORITY, &Dsa::new(65, 9), false, encrypts_keys());
            assert!(encrypt(BODY, &[cert], Cipher::Aes256Cbc, &mut rng()).is_err(), "ML-KEM-{level}, {} bytes", key.len());
        }
    }
}

/// A private key that doesn't hold together opens nothing: a seed and an expanded key that
/// aren't the same key's (RFC 9935 §8), an expanded key whose public key hash is wrong
/// (FIPS 203 §7.3), a seed a byte short, junk.
#[test]
fn a_private_key_that_doesnt_hold_together_opens_nothing() {
    let (kem, kim) = kim(512);
    let sealed = encrypt(BODY, std::slice::from_ref(&kim), Cipher::Aes256Cbc, &mut rng()).unwrap();
    let opens = |key: Vec<u8>| decrypt(&sealed, &Identity { key, chain: vec![kim.clone()] }, &mut rng());
    assert_eq!(opens(kem.pkcs8(Form::Both)).unwrap().0, BODY);
    let mixed = Kem { expanded: Kem::new(512, 8).expanded, ..kem.clone() };
    let mut hash = kem.clone();
    let n = hash.expanded.len();
    hash.expanded[n - 40] ^= 1;
    let cases = [
        ("the seed with another key's expanded form", mixed.pkcs8(Form::Both)),
        ("a wrong public key hash", hash.pkcs8(Form::Expanded)),
        ("a seed a byte short", pkcs8(oids::ML_KEM_512, &tlv(0x80, &[7; 63]))),
        ("the seed as an OCTET STRING", pkcs8(oids::ML_KEM_512, &tlv(0x04, &[7; 64]))),
        ("another level's key", Kem::new(768, 7).pkcs8(Form::Seed)),
        ("junk", b"junk".to_vec()),
    ];
    for (what, key) in cases {
        assert_eq!(opens(key), Err(Error::Decrypt), "{what}");
    }
}

/// An ML-KEM key is encrypted to when its certificate says it encrypts keys, or says nothing
/// (RFC 9629 §3); an ML-DSA key never is; RSA and EC keys are as before.
#[test]
fn an_ml_kem_key_for_something_else_isnt_encrypted_to() {
    let kem = Kem::new(768, 7);
    let with = |usage| issue("CN=Kim Quantum", Some("kim@example.com"), kem.spki(), AUTHORITY, &Dsa::new(65, 9), false, usage);
    let signs = Some(KeyUsage(KeyUsages::DigitalSignature.into()));
    let both = Some(KeyUsage(KeyUsages::DigitalSignature | KeyUsages::KeyEncipherment));
    assert!(cert::encrypts_to(&with(None)) && cert::encrypts_to(&with(both)) && !cert::encrypts_to(&with(signs)));
    assert!(matches!(encrypt(BODY, &[with(signs)], Cipher::Aes256Cbc, &mut rng()), Err(Error::Unsupported(_))));
    assert!(encrypt(BODY, &[with(None)], Cipher::Aes256Cbc, &mut rng()).is_ok());
    assert!(!cert::encrypts_to(&pem("pq-pat.pem")) && !cert::encrypts_to(&pem("pq-ca.pem")));
    assert!(cert::encrypts_to(&pem("riley.pem")) && cert::encrypts_to(&pem("zoe.pem")));
    assert!(!cert::encrypts_to(b"junk"));
}
