// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: post-quantum S/MIME (RFC 9881/9882 ML-DSA signatures, RFC 9936 ML-KEM keys).
//! Pat signs with an ML-DSA key and is encrypted to through an ML-KEM one, two certificates from
//! the same test authority (`pq-ca.pem`): the signing one is never taken for encrypting, by
//! correspondents or by Pat for their own copies.

use super::*;

/// After the post-quantum test certificates were made (2026-12-08).
const PQ_NOW: i64 = 1_797_000_000;

fn pem(name: &str) -> Vec<u8> {
    der::pem::decode_vec(String::from_utf8(testdata(name)).unwrap().as_bytes()).unwrap().1
}

/// Pat's message, signed with ML-DSA-44 (SHA-512), as `multipart/signed`.
fn from_pat() -> Vec<u8> {
    let outer = b"From: Pat Quantum <pat@example.org>\r\nTo: riley@studio.example\r\nSubject: Post-quantum\r\n\
                  Date: Fri, 11 Dec 2026 09:00:00 +0000\r\nMessage-ID: <pq-1@example.org>\r\n";
    let entity = b"Content-Type: text/plain\r\n\r\nHello from a post-quantum signer.\r\n";
    quatrelle_mime::smime::signed_message(outer, entity, &testdata("pq-sig-sha512.der"), "pq-boundary")
}

/// An ML-DSA signature from a trusted authority is trusted; its certificate, only for signing,
/// isn't kept to encrypt to Pat with, nor taken from the address book; the ML-KEM one beside it
/// is, and mail to Pat is encrypted to it.
#[test]
fn an_ml_dsa_signer_is_trusted_and_encrypted_to_through_their_ml_kem_key() {
    let mut s = with_certificate("pq-signer");
    s.clock.now = PQ_NOW;
    s.set_trust_roots(vec![ca(), pem("pq-ca.pem")]);
    open_raw(&mut s, 9701, &from_pat());
    let signed = security(&s).signed.unwrap();
    assert_eq!(signed.seal, Seal::Trusted);
    assert_eq!(signed.cert.unwrap().key, "ML-DSA-44");
    assert!(!s.smime_settings("sample").known.contains_key("pat@example.org"), "a signing key isn't one to encrypt to");
    // The address book with only the signing certificate: none for Pat.
    let (dsa, kem) = (pem("pq-pat.pem"), pem("pq-pat-kem.pem"));
    let found =
        |certs: Vec<Vec<u8>>| Event::DirectoryCertificates { account: "sample".into(), found: vec![("pat@example.org".into(), certs)], error: None };
    s.apply(found(vec![dsa.clone()]));
    assert!(!s.smime_settings("sample").known.contains_key("pat@example.org"));
    // With both: the ML-KEM one, which the signed message read again doesn't replace.
    s.apply(found(vec![kem.clone(), dsa]));
    assert_eq!(s.smime_settings("sample").known.get("pat@example.org").map(|k| k.cert.clone()), Some(kem.clone()));
    open_raw(&mut s, 9702, &from_pat());
    assert_eq!(security(&s).signed.unwrap().seal, Seal::Trusted);
    assert_eq!(s.smime_settings("sample").known.get("pat@example.org").map(|k| k.cert.clone()), Some(kem.clone()));
    // Mail to Pat goes encrypted to that key and to Riley's own.
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "pat@example.org", "subject": "Plan"})).unwrap();
    s.run("compose.security", &json!({"encrypt": true})).unwrap();
    let sent = s.run("compose.send", &json!({})).unwrap();
    assert!(sent.get("protecting").is_some(), "{sent}");
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Protect { encrypt_to, .. } if encrypt_to.contains(&kem) && encrypt_to.len() == 2)));
}

/// The network layer's answer to importing Pat's `.p12` files: `chain` in use, `older` kept.
fn kept(s: &mut Session, chain: &[&str], older: &[&str], for_reading: bool) {
    let certs = |names: &[&str]| names.iter().map(|n| pem(n)).collect::<Vec<_>>();
    s.apply(Event::Identity { account: "sample".into(), chain: certs(chain), older: certs(older), for_reading, error: None });
}

/// A message to Ana, signed and encrypted as asked: the job, or the reason it can't go.
fn to_ana(s: &mut Session, sign: bool, encrypt: bool) -> Result<Job, String> {
    s.take_jobs();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@posteo.example", "subject": "Plan"})).unwrap();
    s.run("compose.security", &json!({"sign": sign, "encrypt": encrypt})).unwrap();
    s.run("compose.send", &json!({})).map_err(|e| e.to_string())?;
    Ok(s.take_jobs().into_iter().find(|j| matches!(j, Job::Protect { .. })).unwrap())
}

/// One's own ML-DSA certificate signs and one's ML-KEM certificate, kept beside it, decrypts:
/// the Sent copy is encrypted to the ML-KEM one. Either alone says what it can't do.
#[test]
fn ones_own_ml_dsa_certificate_signs_and_ml_kem_one_decrypts() {
    let mut s = sample_session("pq-own");
    s.clock.now = PQ_NOW;
    let ana = pem("ana.pem");
    s.apply(Event::DirectoryCertificates { account: "sample".into(), found: vec![("ana@posteo.example".into(), vec![ana.clone()])], error: None });
    let said = |s: &Session, text: &str| s.notices.iter().any(|n| n.text.contains(text));
    // The ML-DSA one first: it signs from now on; it can't be encrypted to.
    kept(&mut s, &["pq-pat.pem", "pq-ca.pem"], &[], false);
    assert!(s.smime_settings("sample").sign && said(&s, "new messages are signed"));
    let err = to_ana(&mut s, true, true).unwrap_err();
    assert!(err.contains("only signs"), "{err}");
    assert!(matches!(to_ana(&mut s, true, false), Ok(Job::Protect { sign: true, encrypt_to, .. }) if encrypt_to.is_empty()));
    // The ML-KEM one beside it: kept for reading, said so; the Sent copy is encrypted to it.
    kept(&mut s, &["pq-pat.pem", "pq-ca.pem"], &["pq-pat-kem.pem"], true);
    assert!(said(&s, "only decrypts"), "{:?}", s.notices);
    assert_eq!(s.identity("sample").unwrap().key, "ML-DSA-44");
    let job = to_ana(&mut s, true, true).unwrap();
    assert!(matches!(job, Job::Protect { sign: true, encrypt_to, .. } if encrypt_to == [ana.clone(), pem("pq-pat-kem.pem")]));
    done(s);

    // The ML-KEM one alone: it decrypts; signing isn't turned on, and asked for, it's refused.
    let mut s = sample_session("pq-own-kem");
    s.clock.now = PQ_NOW;
    s.apply(Event::DirectoryCertificates { account: "sample".into(), found: vec![("ana@posteo.example".into(), vec![ana.clone()])], error: None });
    kept(&mut s, &["pq-pat-kem.pem", "pq-ca.pem"], &[], false);
    assert!(!s.smime_settings("sample").sign && said(&s, "it decrypts mail sent to it"));
    let err = to_ana(&mut s, true, true).unwrap_err();
    assert!(err.contains("only decrypts"), "{err}");
    assert!(
        matches!(to_ana(&mut s, false, true), Ok(Job::Protect { sign: false, encrypt_to, .. }) if encrypt_to == [ana.clone(), pem("pq-pat-kem.pem")])
    );
    // The ML-DSA one after it: it signs, and signing is turned on.
    kept(&mut s, &["pq-pat.pem", "pq-ca.pem"], &["pq-pat-kem.pem"], false);
    assert!(s.smime_settings("sample").sign);
    done(s);
}
