// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What reading a Nextcloud answer that carries a secret (an app password, a Client Push token)
//! leaves of it once the answer and the secret are let go.

use quatrelle_shield::Zeroizing;
use quatrelle_shield::testing::Probe;

use super::*;

/// A marker no other test has (after a prefix of 32 bytes without a space: a freed block's first bytes are the allocator's), as
/// text in a wiped buffer, with the probe for it.
fn marker() -> (Zeroizing<String>, Probe) {
    const PREFIX: &str = "allocator-bookkeeping-padding-xxx";
    let mut raw = Zeroizing::new(vec![0u8; 32]);
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut raw[..]).unwrap();
    let mut text = Zeroizing::new(String::with_capacity(PREFIX.len() + 64));
    text.push_str(PREFIX);
    for b in raw.iter() {
        text.push_str(&format!("{b:02x}"));
    }
    let probe = Probe::of(&text.as_bytes()[PREFIX.len()..]);
    (text, probe)
}

/// A Login Flow's end read into a secret leaves no copy of the app password behind: not in the
/// parsed tree of an answer, which is no more.
#[test]
fn reading_a_login_flows_end_leaves_no_copy_of_the_app_password() {
    let (password, probe) = marker();
    let body = Zeroizing::new(format!(r#"{{"server":"https://cloud.studio.example","loginName":"ana","appPassword":"{}"}}"#, *password).into_bytes());
    let (login, secret) = login_answer_of(&body, "https://cloud.studio.example").unwrap();
    assert_eq!((login.as_str(), secret.0.as_str()), ("ana", password.as_str()));
    drop((body, secret, password));
    assert!(!probe.in_memory(), "the app password is left in memory by reading the answer");
}

/// The same for the app password a typed one is exchanged for (`core/getapppassword`).
#[test]
fn reading_the_exchanged_app_password_leaves_no_copy_of_it() {
    let (password, probe) = marker();
    let body = Zeroizing::new(format!(r#"{{"ocs":{{"meta":{{"status":"ok"}},"data":{{"apppassword":"{}"}}}}}}"#, *password).into_bytes());
    let secret = app_password_of(&body).unwrap();
    assert_eq!(secret.0.as_str(), password.as_str());
    drop((body, secret, password));
    assert!(!probe.in_memory(), "the app password is left in memory by reading the answer");
    assert!(app_password_of(br#"{"ocs":{"data":{}}}"#).is_ok_and(|s| s.0.is_empty()));
    assert!(app_password_of(b"[]").is_err());
}
