// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which authorities have an ECDSA P-256 key ([`cert::p256_authority`]), as a server's chain is
//! read for File › Info: OpenSSL's test authorities, and certificates made here, whose
//! signatures nothing checks (only the key and basicConstraints are read).

use super::*;
use der::asn1::{BitString, ObjectIdentifier, OctetString};
use der::{Decode as _, Encode as _};
use x509_cert::ext::Extension;
use x509_cert::ext::pkix::BasicConstraints;

/// The key of OpenSSL's test root, on P-256.
fn p256_key() -> spki::SubjectPublicKeyInfoOwned {
    x509_cert::Certificate::from_der(&pem("chain-root.pem")).unwrap().tbs_certificate().subject_public_key_info().clone()
}

/// A key made here, on P-384.
fn p384_key() -> spki::SubjectPublicKeyInfoOwned {
    use p384::elliptic_curve::Generate as _;
    let key = p384::ecdsa::SigningKey::generate_from_rng(&mut rng());
    spki::SubjectPublicKeyInfoOwned {
        algorithm: spki::AlgorithmIdentifierOwned { oid: oids::EC_PUBLIC_KEY, parameters: Some(der::Any::encode_from(&oids::P384).unwrap()) },
        subject_public_key: BitString::from_bytes(key.verifying_key().to_sec1_point(false).as_bytes()).unwrap(),
    }
}

/// A certificate with the key `key`, an authority's when `ca`, with an extension of `padding`
/// bytes besides when there are any (under the enterprise number kept for documentation, RFC
/// 5612); its signature is only bytes.
fn made(key: spki::SubjectPublicKeyInfoOwned, ca: bool, padding: usize) -> Vec<u8> {
    let root = x509_cert::Certificate::from_der(&pem("chain-root.pem")).unwrap();
    let alg = spki::AlgorithmIdentifierOwned { oid: oids::ECDSA_WITH_SHA256, parameters: None };
    let basic = BasicConstraints { ca, path_len_constraint: None }.to_der().unwrap();
    let mut extensions = vec![Extension { extn_id: oids::BASIC_CONSTRAINTS, critical: true, extn_value: OctetString::new(basic).unwrap() }];
    if padding > 0 {
        let example = ObjectIdentifier::new_unwrap("1.3.6.1.4.1.32473.1");
        extensions.push(Extension { extn_id: example, critical: false, extn_value: OctetString::new(vec![0u8; padding]).unwrap() });
    }
    let tbs = Tbs {
        version: x509_cert::Version::V3,
        serial_number: x509_cert::serial_number::SerialNumber::new(&[9]).unwrap(),
        signature: alg.clone(),
        issuer: "CN=Test Root".parse().unwrap(),
        validity: *root.tbs_certificate().validity(),
        subject: "CN=Test Authority".parse().unwrap(),
        subject_public_key_info: key,
        extensions: Some(extensions),
    }
    .to_der()
    .unwrap();
    let inner = [tbs, alg.to_der().unwrap(), BitString::from_bytes(&[7u8; 64]).unwrap().to_der().unwrap()].concat();
    der::Any::new(der::Tag::Sequence, inner).unwrap().to_der().unwrap()
}

/// OpenSSL's authorities: those on P-256 are told, the RSA one and the ML-DSA one aren't; nor
/// is a certificate on P-256 that isn't an authority's.
#[test]
fn an_authority_on_p256_is_told_and_no_other() {
    assert!(cert::p256_authority(&pem("chain-root.pem")));
    assert!(cert::p256_authority(&pem("chain-ca-ok.pem")));
    assert!(!cert::p256_authority(&pem("ca.pem")), "RSA");
    assert!(!cert::p256_authority(&pem("pq-ca.pem")), "ML-DSA");
    assert!(!cert::p256_authority(&pem("zoe.pem")), "on P-256, but no authority");
    assert!(!cert::p256_authority(&pem("chain-ana.pem")), "on P-256, but no authority");
}

/// Made here: an authority on P-256 is told, the same key not an authority's isn't; one on
/// P-384 isn't, nor one whose curve isn't named.
#[test]
fn only_the_p256_curve_is_told() {
    assert!(cert::p256_authority(&made(p256_key(), true, 0)));
    assert!(!cert::p256_authority(&made(p256_key(), false, 0)));
    assert!(!cert::p256_authority(&made(p384_key(), true, 0)));
    let unnamed =
        spki::SubjectPublicKeyInfoOwned { algorithm: spki::AlgorithmIdentifierOwned { parameters: None, ..p256_key().algorithm }, ..p256_key() };
    assert!(!cert::p256_authority(&made(unnamed, true, 0)));
}

/// What can't be read says nothing, and never panics: cut short anywhere, bytes of any kind,
/// nothing at all, and an authority on P-256 longer than [`cert::AUTHORITY_READ_MAX`], which
/// isn't read.
#[test]
fn what_cant_be_read_says_nothing() {
    let root = pem("chain-root.pem");
    for len in 0..root.len() {
        assert!(!cert::p256_authority(&root[..len]), "{len} bytes");
    }
    for junk in [&[0x30, 0x80, 0, 0][..], &[0xFF; 64], &[0x30, 0x84, 0xFF, 0xFF, 0xFF, 0xFF]] {
        assert!(!cert::p256_authority(junk), "{junk:?}");
    }
    let long = made(p256_key(), true, cert::AUTHORITY_READ_MAX);
    assert!(long.len() > cert::AUTHORITY_READ_MAX);
    assert!(!cert::p256_authority(&long));
    assert!(cert::p256_authority(&made(p256_key(), true, cert::AUTHORITY_READ_MAX / 2)), "the same, short enough to be read");
}
