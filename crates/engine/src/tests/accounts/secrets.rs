// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The secrets a command's params carry (passwords, passphrases, a PIN) are taken into wiped
//! `Secret`s at once: what the commands pass on holds no plain `String` of them.

use super::*;
use crate::p;
use quatrelle_model::Secret;

/// `p::secret` gives a secret only for a string, and what it gives never shows in `Debug`.
#[test]
fn a_secret_param_is_taken_into_a_wiped_secret() {
    let v = json!({"password": "hunter2-invented", "n": 3, "none": null, "empty": ""});
    let got = p::secret(&v, "password").unwrap();
    assert_eq!(got.0.as_str(), "hunter2-invented");
    assert!(!format!("{got:?}").contains("hunter2"), "{got:?}");
    assert!(p::secret(&v, "n").is_none() && p::secret(&v, "none").is_none() && p::secret(&v, "absent").is_none());
    assert!(p::secret(&v, "empty").is_some_and(|s: Secret| s.0.is_empty()));
}

/// The commands that take a secret refuse a missing or non-text one, and pass a good one on as a
/// `Secret`, never shown by the job's `Debug`.
#[test]
fn the_commands_pass_their_secrets_on_as_secrets() {
    let mut s = Session::open(Some(temp("secrets-params")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw-invented-1", "imapHost": "m.studio.example", "imapPort": 993, "imapSecurity": "tls", "smtpHost": "m.studio.example", "smtpPort": 465, "smtpSecurity": "tls"})).unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    let jobs = s.take_jobs();
    let started = jobs.iter().find_map(|j| match j {
        Job::Start { password: Some(p), .. } => Some(p.clone()),
        _ => None,
    });
    assert_eq!(started.unwrap().0.as_str(), "pw-invented-1");
    for junk in [json!({"account": id, "password": 5}), json!({"account": id, "password": ""}), json!({"account": id})] {
        assert!(s.run("account.setPassword", &junk).is_err(), "{junk}");
    }
    assert!(s.take_jobs().is_empty());
    s.run("account.setPassword", &json!({"account": id, "password": "pw-invented-2"})).unwrap();
    let jobs = s.take_jobs();
    let job = jobs.iter().find(|j| matches!(j, Job::Start { .. })).unwrap();
    assert!(!format!("{job:?}").contains("pw-invented"), "{job:?}");
    assert!(matches!(job, Job::Start { password: Some(p), .. } if p.0.as_str() == "pw-invented-2"));
    s.run("security.findKeys", &json!({"module": "/usr/lib/x.so", "pin": "pin-invented"})).unwrap();
    let jobs = s.take_jobs();
    let job = jobs.iter().find(|j| matches!(j, Job::FindHeldKeys { .. })).unwrap();
    assert!(!format!("{job:?}").contains("pin-invented"), "{job:?}");
    assert!(s.run("pgp.backup", &json!({"account": id, "fingerprint": "AB", "passphrase": 7, "path": "/x"})).is_err());
}
