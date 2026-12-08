// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! RSA keys too short to keep mail private: a certificate kept for someone whose key is under
//! 2048 bits isn't encrypted to, and the refusal says whose key it is and how long.

use super::*;

/// Sam's certificate (made with `openssl req -x509 -newkey rsa:1024`, for a made-up person).
fn sam() -> Vec<u8> {
    der::pem::decode_vec(String::from_utf8(testdata("sam-1024.pem")).unwrap().as_bytes()).unwrap().1
}

#[test]
fn nothing_goes_encrypted_to_a_short_certificate() {
    let s = with_certificate("smime-short-rsa");
    // Taken from the address book, at its word: only the length of its key stands in the way.
    let mut settings = s.smime_settings("sample");
    settings.known.insert("sam@short.example".into(), crate::session::KnownCert { cert: sam(), directory: true, seen: LATER, ..Default::default() });
    let store = s.store.clone().unwrap();
    store.save_account_doc("sample", "smime.json", &settings).unwrap();
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(LATER, 0));
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "Sam <sam@short.example>", "subject": "Plan"})).unwrap();
    s.run("compose.security", &json!({"encrypt": true})).unwrap();
    let reach = s.run("compose.encryption", &json!({})).unwrap();
    assert_eq!((reach["can"].clone(), reach["missing"].clone()), (json!(false), json!(["sam@short.example"])), "{reach}");
    assert_eq!(reach["short"], json!([{"email": "sam@short.example", "bits": 1024}]));
    let err = s.run("compose.send", &json!({})).unwrap_err().to_string();
    assert!(
        err.contains(
            "sam@short.example's key is 1024 bits, too short to keep the message private: ask them for a new certificate, or send without encryption"
        ),
        "{err}"
    );
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Protect { .. })), "nothing is encrypted");
    done(s);
}
