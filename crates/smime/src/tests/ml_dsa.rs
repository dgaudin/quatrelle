// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! ML-DSA signatures and chains, against OpenSSL 3.5's (`testdata/pq-*`: an ML-DSA-65 authority
//! and Pat, a made-up person whose key is ML-DSA-44) and certificates made here by small ML-DSA
//! authorities of the test's own, from fixed seeds.

use super::*;
use ::cms::cert::IssuerAndSerialNumber;
use ::cms::content_info::{CmsVersion, ContentInfo};
use ::cms::signed_data::{EncapsulatedContentInfo, SignedData, SignerIdentifier, SignerInfo, SignerInfos};
use ::ml_dsa::signature::Keypair as _;
use ::ml_dsa::{MlDsa44, MlDsa65, MlDsa87, SigningKey};
use der::asn1::{BitString, ObjectIdentifier, OctetString, SetOfVec};
use der::{Decode as _, Encode as _};
use spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};
use x509_cert::ext::pkix::{KeyUsage, KeyUsages};

/// What OpenSSL signed (`pq-sig-*.der`, detached), with its CR LF line ends.
const PQ_BODY: &[u8] = b"Content-Type: text/plain\r\n\r\nHello from a post-quantum signer.\r\n";

/// A while after OpenSSL's certificates were made (2026-12-08; they run ten years).
const PQ_NOW: i64 = 1_797_000_000;

/// An ML-DSA key of one of the three parameter sets.
pub(super) enum Dsa {
    L44(SigningKey<MlDsa44>),
    L65(SigningKey<MlDsa65>),
    L87(SigningKey<MlDsa87>),
}

impl Dsa {
    /// A key of parameter set `level` (44, 65 or 87), the same every run for the same `n`.
    pub(super) fn new(level: u16, n: u8) -> Dsa {
        let seed = [n; 32].into();
        match level {
            44 => Dsa::L44(SigningKey::from_seed(&seed)),
            65 => Dsa::L65(SigningKey::from_seed(&seed)),
            _ => Dsa::L87(SigningKey::from_seed(&seed)),
        }
    }

    pub(super) fn oid(&self) -> ObjectIdentifier {
        match self {
            Dsa::L44(_) => oids::ML_DSA_44,
            Dsa::L65(_) => oids::ML_DSA_65,
            Dsa::L87(_) => oids::ML_DSA_87,
        }
    }

    /// The public key, as a certificate carries it (RFC 9881 §4).
    pub(super) fn spki(&self) -> SubjectPublicKeyInfoOwned {
        let public = match self {
            Dsa::L44(k) => k.verifying_key().encode().to_vec(),
            Dsa::L65(k) => k.verifying_key().encode().to_vec(),
            Dsa::L87(k) => k.verifying_key().encode().to_vec(),
        };
        SubjectPublicKeyInfoOwned {
            algorithm: AlgorithmIdentifierOwned { oid: self.oid(), parameters: None },
            subject_public_key: BitString::from_bytes(&public).unwrap(),
        }
    }

    /// Pure ML-DSA over `message`, with an empty context.
    pub(super) fn sign(&self, message: &[u8]) -> Vec<u8> {
        match self {
            Dsa::L44(k) => k.expanded_key().sign_deterministic(message, &[]).unwrap().encode().to_vec(),
            Dsa::L65(k) => k.expanded_key().sign_deterministic(message, &[]).unwrap().encode().to_vec(),
            Dsa::L87(k) => k.expanded_key().sign_deterministic(message, &[]).unwrap().encode().to_vec(),
        }
    }
}

/// A certificate for `subject` (`email` its address) with the key `spki`, issued by `issuer` (its
/// name) with `by`'s key; an authority when `ca`; `usage` its key usage, when it says one.
pub(super) fn issue(
    subject: &str,
    email: Option<&str>,
    spki: SubjectPublicKeyInfoOwned,
    issuer: &str,
    by: &Dsa,
    ca: bool,
    usage: Option<KeyUsage>,
) -> Vec<u8> {
    use x509_cert::ext::pkix::{BasicConstraints, SubjectAltName, SubjectKeyIdentifier, name::GeneralName};
    let riley = x509_cert::Certificate::from_der(&riley().chain[0]).unwrap();
    let alg = AlgorithmIdentifierOwned { oid: by.oid(), parameters: None };
    let id = cert::Hash::Sha256.digest(&spki.to_der().unwrap());
    let ext = |extn_id, critical, value: Vec<u8>| x509_cert::ext::Extension { extn_id, critical, extn_value: OctetString::new(value).unwrap() };
    // The key identifier as RFC 5280 §4.2.1.2 (1) has it: the SHA-1 of the key's bits.
    let key_id = cert::Hash::Sha1.digest(spki.subject_public_key.raw_bytes());
    let mut extensions = vec![ext(oids::SUBJECT_KEY_ID, false, SubjectKeyIdentifier(OctetString::new(key_id).unwrap()).to_der().unwrap())];
    if ca {
        extensions.push(ext(oids::BASIC_CONSTRAINTS, true, BasicConstraints { ca: true, path_len_constraint: None }.to_der().unwrap()));
    }
    if let Some(u) = usage {
        extensions.push(ext(oids::KEY_USAGE, true, u.to_der().unwrap()));
    }
    if let Some(email) = email {
        let san = SubjectAltName(vec![GeneralName::Rfc822Name(der::asn1::Ia5String::new(email).unwrap())]);
        extensions.push(ext(oids::SUBJECT_ALT_NAME, false, san.to_der().unwrap()));
    }
    let tbs = Tbs {
        version: x509_cert::Version::V3,
        // Each certificate its own serial number, as an authority gives them.
        serial_number: x509_cert::serial_number::SerialNumber::new(&[0x40, id[20], id[21], id[22]]).unwrap(),
        signature: alg.clone(),
        issuer: issuer.parse().unwrap(),
        validity: *riley.tbs_certificate().validity(),
        subject: subject.parse().unwrap(),
        subject_public_key_info: spki,
        extensions: Some(extensions),
    }
    .to_der()
    .unwrap();
    let signature = by.sign(&tbs);
    let inner = [tbs, alg.to_der().unwrap(), BitString::from_bytes(&signature).unwrap().to_der().unwrap()].concat();
    der::Any::new(der::Tag::Sequence, inner).unwrap().to_der().unwrap()
}

/// An authority's key usage.
pub(super) fn signs_certificates() -> Option<KeyUsage> {
    Some(KeyUsage(KeyUsages::KeyCertSign | KeyUsages::CRLSign))
}

/// `content`'s digest with the algorithm `digest`.
fn digest_of(digest: ObjectIdentifier, content: &[u8]) -> Vec<u8> {
    use shake::{ExtendableOutput as _, Update as _, XofReader as _};
    if digest == oids::SHAKE256 {
        let mut h = shake::Shake256::default();
        h.update(content);
        let mut out = vec![0u8; 64];
        h.finalize_xof().read(&mut out);
        return out;
    }
    cert::Hash::from_oid(&digest).unwrap().digest(content)
}

/// A detached signature over `content` by `key`, carrying `chain` (its certificate first), made
/// as RFC 9882 has it: over the signed attributes, the content's digest by `digest` among them,
/// and an algorithm-protection attribute naming `protection` (digest, signature) when given.
pub(super) fn signed_by(
    content: &[u8],
    chain: &[Vec<u8>],
    key: &Dsa,
    digest: ObjectIdentifier,
    protection: Option<(ObjectIdentifier, ObjectIdentifier)>,
) -> Vec<u8> {
    let leaf = x509_cert::Certificate::from_der(&chain[0]).unwrap();
    let alg = |oid| AlgorithmIdentifierOwned { oid, parameters: None };
    let attr = |oid, value: der::Any| {
        let mut values = SetOfVec::new();
        values.insert(value).unwrap();
        x509_cert::attr::Attribute { oid, values }
    };
    let mut attrs = SetOfVec::new();
    attrs.insert(attr(oids::CONTENT_TYPE, der::Any::encode_from(&oids::DATA).unwrap())).unwrap();
    attrs.insert(attr(oids::MESSAGE_DIGEST, der::Any::encode_from(&OctetString::new(digest_of(digest, content)).unwrap()).unwrap())).unwrap();
    if let Some((d, s)) = protection {
        // SEQUENCE { digestAlgorithm, [1] IMPLICIT signatureAlgorithm } (RFC 6211 §2), by hand.
        let s = alg(s).to_der().unwrap();
        let implicit = der::Any::new(der::Tag::ContextSpecific { constructed: true, number: der::TagNumber(1) }, s[2..].to_vec()).unwrap();
        let value = der::Any::new(der::Tag::Sequence, [alg(d).to_der().unwrap(), implicit.to_der().unwrap()].concat()).unwrap();
        attrs.insert(attr(oids::CMS_ALGORITHM_PROTECTION, value)).unwrap();
    }
    let signature = key.sign(&attrs.to_der().unwrap());
    let si = SignerInfo {
        version: CmsVersion::V1,
        sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: leaf.tbs_certificate().issuer().clone(),
            serial_number: leaf.tbs_certificate().serial_number().clone(),
        }),
        digest_alg: alg(digest),
        signed_attrs: Some(attrs),
        signature_algorithm: alg(key.oid()),
        signature: OctetString::new(signature).unwrap(),
        unsigned_attrs: None,
    };
    let mut digests = SetOfVec::new();
    digests.insert(alg(digest)).unwrap();
    let mut signers = SetOfVec::new();
    signers.insert(si).unwrap();
    let sd = SignedData {
        version: CmsVersion::V1,
        digest_algorithms: digests,
        encap_content_info: EncapsulatedContentInfo { econtent_type: oids::DATA, econtent: None },
        certificates: None,
        crls: None,
        signer_infos: SignerInfos(signers),
    };
    let ci = ContentInfo { content_type: oids::SIGNED_DATA, content: der::Any::encode_from(&sd).unwrap() }.to_der().unwrap();
    let mut certs = chain.to_vec();
    certs.sort();
    carrying(&ci, &certs)
}

/// `cms` (a signature with one signer) with its signature value changed by `f`, the rest as it was.
fn with_signature_changed(cms: &[u8], f: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let certs = certificates(cms).unwrap();
    let ci = ContentInfo::from_der(cms).unwrap();
    let mut sd: SignedData = ci.content.decode_as().unwrap();
    let si = sd.signer_infos.0.iter().next().unwrap().clone();
    let mut signature = si.signature.as_bytes().to_vec();
    f(&mut signature);
    let mut signers = SetOfVec::new();
    signers.insert(SignerInfo { signature: OctetString::new(signature).unwrap(), ..si }).unwrap();
    sd.signer_infos = SignerInfos(signers);
    sd.certificates = None;
    carrying(&ContentInfo { content_type: ci.content_type, content: der::Any::encode_from(&sd).unwrap() }.to_der().unwrap(), &certs)
}

/// A root (ML-DSA-87), an intermediate authority (ML-DSA-65) it issued, and Kai (ML-DSA-44), whom
/// the intermediate issued: each certificate, then Kai's key.
fn chain() -> (Vec<u8>, Vec<u8>, Vec<u8>, Dsa) {
    let (root_key, mid_key, kai_key) = (Dsa::new(87, 1), Dsa::new(65, 2), Dsa::new(44, 3));
    let root = issue("CN=Lattice Root", None, root_key.spki(), "CN=Lattice Root", &root_key, true, signs_certificates());
    let mid = issue("CN=Lattice Mail CA", None, mid_key.spki(), "CN=Lattice Root", &root_key, true, signs_certificates());
    let usage = Some(KeyUsage(KeyUsages::DigitalSignature | KeyUsages::NonRepudiation));
    let kai = issue("CN=Kai Example", Some("kai@example.com"), kai_key.spki(), "CN=Lattice Mail CA", &mid_key, false, usage);
    (root, mid, kai, kai_key)
}

#[test]
fn openssl_ml_dsa_signatures_hold_and_chain_to_their_authority() {
    let (pat, ca) = (pem("pq-pat.pem"), pem("pq-ca.pem"));
    for name in ["pq-sig-sha512.der", "pq-sig-shake256.der"] {
        let (signed, _) = verify(&data(name), Some(PQ_BODY)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(signed.signer, pat, "{name}");
        assert!(signed.weak.is_empty(), "{name}");
        assert!(signed.certs.contains(&ca), "{name}: it carries its authority");
        let problems = cert::check(&signed.signer, &signed.certs, std::slice::from_ref(&ca), PQ_NOW, "pat@example.org").unwrap();
        assert_eq!(problems, Vec::<Problem>::new(), "{name}");
        // Its content changed: it doesn't hold.
        let changed = PQ_BODY.iter().map(|b| if *b == b'H' { b'J' } else { *b }).collect::<Vec<u8>>();
        assert_eq!(verify(&data(name), Some(&changed)), Err(Error::BadSignature), "{name}");
    }
    assert_eq!(cert::info(&pat).unwrap().key, "ML-DSA-44");
    assert_eq!(cert::info(&ca).unwrap().key, "ML-DSA-65");
}

#[test]
fn a_tampered_ml_dsa_signature_is_refused() {
    let sig = data("pq-sig-sha512.der");
    let flipped = with_signature_changed(&sig, |s| {
        let last = s.len() - 1;
        s[last] ^= 1;
    });
    assert_eq!(verify(&flipped, Some(PQ_BODY)), Err(Error::BadSignature));
    for wrong_length in [with_signature_changed(&sig, |s| s.truncate(s.len() - 1)), with_signature_changed(&sig, |s| s.push(0))] {
        assert_eq!(verify(&wrong_length, Some(PQ_BODY)), Err(Error::BadSignature));
    }
    // Made by another ML-DSA-44 key, under Pat's certificate.
    let other = signed_by(PQ_BODY, &[pem("pq-pat.pem")], &Dsa::new(44, 9), oids::SHA512, None);
    assert_eq!(verify(&other, Some(PQ_BODY)), Err(Error::BadSignature));
}

#[test]
fn an_ml_dsa_chain_holds_to_its_root_and_no_further() {
    let (root, mid, kai, key) = chain();
    let sig = signed_by(BODY, &[kai.clone(), mid.clone()], &key, oids::SHA512, Some((oids::SHA512, oids::ML_DSA_44)));
    let (signed, _) = verify(&sig, Some(BODY)).unwrap();
    assert_eq!(signed.signer, kai);
    let roots = std::slice::from_ref(&root);
    assert_eq!(cert::check(&kai, &signed.certs, roots, NOW, "kai@example.com").unwrap(), Vec::<Problem>::new());
    let (_, path) = cert::check_with_path(&kai, &signed.certs, roots, NOW, "kai@example.com").unwrap();
    assert_eq!(path, vec![kai.clone(), mid.clone(), root.clone()]);
    // The intermediate missing: no chain.
    assert_eq!(cert::check(&kai, &[], roots, NOW, "kai@example.com").unwrap(), vec![Problem::UnknownIssuer]);
    assert_eq!(cert::info(&root).unwrap().key, "ML-DSA-87");
}

#[test]
fn an_unknown_ml_dsa_authority_stays_unknown() {
    let (root, mid, kai, _) = chain();
    // OpenSSL's Pat carries their authority: it isn't trusted for that, nor because another
    // ML-DSA authority is.
    let (signed, _) = verify(&data("pq-sig-sha512.der"), Some(PQ_BODY)).unwrap();
    assert_eq!(cert::check(&signed.signer, &signed.certs, &[], PQ_NOW, "pat@example.org").unwrap(), vec![Problem::UnknownIssuer]);
    assert_eq!(
        cert::check(&signed.signer, &signed.certs, std::slice::from_ref(&root), PQ_NOW, "pat@example.org").unwrap(),
        vec![Problem::UnknownIssuer]
    );
    // A root of the same name with another key vouches for nothing it didn't sign.
    let impostor_key = Dsa::new(87, 7);
    let impostor = issue("CN=Lattice Root", None, impostor_key.spki(), "CN=Lattice Root", &impostor_key, true, signs_certificates());
    assert_eq!(cert::check(&kai, std::slice::from_ref(&mid), &[impostor], NOW, "kai@example.com").unwrap(), vec![Problem::UnknownIssuer]);
    // The intermediate, carried by the message, isn't a root.
    assert_eq!(cert::check(&kai, std::slice::from_ref(&mid), &[], NOW, "kai@example.com").unwrap(), vec![Problem::UnknownIssuer]);
}

#[test]
fn ml_dsa_keys_and_signatures_have_one_length_each() {
    let message = b"tbs";
    for (level, key_len, sig_len) in [(44, 1312, 2420), (65, 1952, 3309), (87, 2592, 4627)] {
        let key = Dsa::new(level, 5);
        let spki = key.spki();
        let alg = AlgorithmIdentifierOwned { oid: key.oid(), parameters: None };
        let sig = key.sign(message);
        assert_eq!((spki.subject_public_key.raw_bytes().len(), sig.len()), (key_len, sig_len), "ML-DSA-{level}");
        assert!(cert::signature_holds(&spki, &alg, None, message, &sig), "ML-DSA-{level}");
        assert!(!cert::signature_holds(&spki, &alg, None, b"tbz", &sig), "ML-DSA-{level}: another message");
        for wrong in [sig[..sig_len - 1].to_vec(), [sig.as_slice(), &[0]].concat(), Vec::new()] {
            assert!(!cert::signature_holds(&spki, &alg, None, message, &wrong), "ML-DSA-{level}: a signature of {} bytes", wrong.len());
        }
        let public = spki.subject_public_key.raw_bytes();
        for wrong in [public[..key_len - 1].to_vec(), [public, &[0]].concat()] {
            let short = SubjectPublicKeyInfoOwned { algorithm: spki.algorithm.clone(), subject_public_key: BitString::from_bytes(&wrong).unwrap() };
            assert!(!cert::signature_holds(&short, &alg, None, message, &sig), "ML-DSA-{level}: a key of {} bytes", wrong.len());
        }
        // Parameters, where there are none (RFC 9881 §2).
        let with_null = AlgorithmIdentifierOwned { oid: key.oid(), parameters: Some(der::Any::null()) };
        assert!(!cert::signature_holds(&spki, &with_null, None, message, &sig), "ML-DSA-{level}");
    }
    // A signature algorithm of another parameter set than the key's.
    let key = Dsa::new(44, 5);
    let as_65 = AlgorithmIdentifierOwned { oid: oids::ML_DSA_65, parameters: None };
    assert!(!cert::signature_holds(&key.spki(), &as_65, None, message, &key.sign(message)));
}

#[test]
fn ml_dsa_takes_a_digest_as_strong_as_itself() {
    let (_, mid, kai, kai_key) = chain();
    // ML-DSA-44 reads SHA-256 to SHA-512 and SHAKE256 (RFC 9882 Table 1); never SHA-1.
    for digest in [oids::SHA256, oids::SHA384, oids::SHA512, oids::SHAKE256] {
        let sig = signed_by(BODY, &[kai.clone(), mid.clone()], &kai_key, digest, None);
        assert!(verify(&sig, Some(BODY)).is_ok(), "{digest}");
    }
    let sha1 = signed_by(BODY, std::slice::from_ref(&kai), &kai_key, oids::SHA1, None);
    assert_eq!(verify(&sha1, Some(BODY)), Err(Error::BadSignature));
    // ML-DSA-87 reads only SHA-512 and SHAKE256.
    let key = Dsa::new(87, 4);
    let lee = issue("CN=Lee Example", Some("lee@example.com"), key.spki(), "CN=Lattice Mail CA", &Dsa::new(65, 2), false, None);
    for (digest, holds) in [(oids::SHA256, false), (oids::SHA384, false), (oids::SHA512, true), (oids::SHAKE256, true)] {
        let sig = signed_by(BODY, std::slice::from_ref(&lee), &key, digest, None);
        assert_eq!(verify(&sig, Some(BODY)).is_ok(), holds, "{digest}");
    }
}

#[test]
fn an_algorithm_protection_attribute_names_what_was_used() {
    let (_, mid, kai, key) = chain();
    let chain = [kai, mid];
    let holds = |protection| verify(&signed_by(BODY, &chain, &key, oids::SHA512, protection), Some(BODY)).is_ok();
    assert!(holds(None));
    assert!(holds(Some((oids::SHA512, oids::ML_DSA_44))));
    // Another digest, or another signature algorithm, than the signer's (RFC 6211 §3.1).
    assert!(!holds(Some((oids::SHA256, oids::ML_DSA_44))));
    assert!(!holds(Some((oids::SHA512, oids::ML_DSA_87))));
    assert!(!holds(Some((oids::SHA512, oids::ECDSA_WITH_SHA256))));
}
