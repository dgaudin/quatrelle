// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a signed or encrypted message sent again, or made the start of a new one: what it
//! says is taken, its protection is put back where the account can, and losing it is said first.

use super::*;
use crate::AgainAsk;

/// A test message as if Riley had sent it.
fn from_riley(name: &str) -> Vec<u8> {
    String::from_utf8(testdata(name)).unwrap().replace("From: Ana <ana@posteo.example>", "From: Riley <riley@studio.example>").into_bytes()
}

/// One's own message, open in Sent Items: elsewhere the user's address in its From proves nothing.
fn open_sent(s: &mut Session, uid: u32, raw: &[u8]) -> quatrelle_model::MessageKey {
    open_raw_in(s, "Sent", uid, raw, quatrelle_model::Flags::default())
}

fn asked(answer: &Value) -> Vec<AgainAsk> {
    serde_json::from_value(answer.get("ask").cloned().unwrap_or_else(|| json!([]))).unwrap()
}

/// Encrypted, it's taken up only once decrypted, and set to be encrypted and signed again, which
/// is said; its draft is never handed out in the clear.
#[test]
fn an_encrypted_message_is_encrypted_again() {
    let mut s = with_certificate("again-encrypted");
    open_sent(&mut s, 9601, &from_riley("encrypted-gcm.eml"));
    let e = s.run("mail.resend", &json!({})).unwrap_err().to_string();
    assert!(e.contains("decrypted first"), "{e}");
    assert!(s.compose.is_none());
    answer_decrypt(&mut s);
    let answer = s.run("mail.resend", &json!({})).unwrap();
    assert!(asked(&answer).is_empty(), "its protection is kept: nothing to ask: {answer}");
    let c = s.compose.clone().unwrap();
    assert!(c.encrypt && c.sign && !c.encrypt_auto, "as a reply to it");
    assert!(c.body.contains("the proof is approved") && c.attachments.is_empty(), "what it says, not what encrypts it: {}", c.body);
    assert!(s.notices.iter().any(|n| n.text.contains("set to be encrypted too")), "{:?}", s.notices);
    done(s);
}

/// Nothing here to encrypt with: said before it opens, and it opens in the clear only once the
/// user went on.
#[test]
fn an_encryption_that_would_be_lost_is_said_first() {
    let mut s = with_certificate("again-in-clear");
    let key = open_sent(&mut s, 9602, &from_riley("encrypted-gcm.eml"));
    answer_decrypt(&mut s);
    // The certificate gone since, the message still open as it was decrypted.
    s.run("security.forget", &json!({"account": "sample"})).unwrap();
    s.take_jobs();
    assert!(s.identity("sample").is_none());
    let answer = s.run("mail.resend", &json!({"key": key.to_id()})).unwrap();
    assert_eq!(asked(&answer), [AgainAsk::NotEncrypted]);
    assert!(s.compose.is_none());
    s.run("mail.resend", &json!({"confirmed": true})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(!c.encrypt && !c.sign && c.body.contains("the proof is approved"));
    done(s);
}

/// Signed: the signature is no file of the new message, and doesn't pass for the user's. One's own
/// is signed again where the account can, else it's said; someone else's never makes the user sign.
#[test]
fn a_signature_is_made_again_never_carried() {
    let mut s = sample_session("again-signed");
    s.clock.now = LATER;
    for (uid, name) in [(9603, "signed-clear.eml"), (9604, "signed-opaque.eml")] {
        open_sent(&mut s, uid, &from_riley(name));
        assert_eq!(asked(&s.run("mail.resend", &json!({})).unwrap()), [AgainAsk::NotSigned], "{name}");
        open_raw(&mut s, uid + 10, &testdata(name));
        let answer = s.run("mail.editAsNew", &json!({})).unwrap();
        assert!(matches!(asked(&answer).as_slice(), [AgainAsk::NotYours { .. }, AgainAsk::NotSigned]), "{name}: {answer}");
        s.run("mail.editAsNew", &json!({"confirmed": true})).unwrap();
        let c = s.compose.clone().unwrap();
        assert!(!c.sign && c.attachments.is_empty() && c.body.contains("the proof is approved"), "{name}: {}", c.body);
        s.run("compose.discard", &json!({})).unwrap();
    }
    done(s);
    let mut s = with_certificate("again-signed-again");
    s.run("security.defaults", &json!({"account": "sample", "sign": false})).unwrap();
    open_sent(&mut s, 9605, &from_riley("signed-clear.eml"));
    assert!(asked(&s.run("mail.resend", &json!({})).unwrap()).is_empty());
    assert!(s.compose.as_ref().unwrap().sign, "signed again as it's sent");
    assert!(s.notices.iter().any(|n| n.text.contains("signed again")));
    s.run("compose.discard", &json!({})).unwrap();
    open_raw(&mut s, 9606, &testdata("signed-clear.eml"));
    s.run("mail.editAsNew", &json!({"confirmed": true})).unwrap();
    assert!(!s.compose.as_ref().unwrap().sign, "someone else's signature asks for none of the user's");
    done(s);
}
