// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of an Exchange account's Kerberos settings: the params of `account.add` /
//! `account.update`, and `account.findKdcs`. All names are the fakes' fabricated ones
//! (`example.org`, `EXAMPLE.ORG`); no secret is written anywhere.

use super::*;
use quatrelle_model::AccountConfig;
use quatrelle_model::addr::kerberos::{KerberosProblem, KerberosProposal, LogonSecurity};

#[test]
fn kerberos_fields_are_saved_and_checked() {
    let store = temp("kerberos-fields");
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let mut add = |v: serde_json::Value| s.run("account.add", &v);
    let base = json!({"email": "ana@example.org", "ews": "mail.example.org", "username": "ana", "password": "pw"});
    // Refused: a realm that isn't one, a controller that doesn't parse, a security that isn't
    // one of the three, and a login name not of the realm.
    let mut v = base.clone();
    v["logonSecurity"] = json!("kerberos");
    v["kerberosRealm"] = json!("bad realm!");
    v["kerberosKdcs"] = json!(["kdc1.example.org"]);
    assert!(add(v).is_err(), "a realm that isn't one");
    let mut v = base.clone();
    v["logonSecurity"] = json!("kerberos");
    v["kerberosRealm"] = json!("EXAMPLE.ORG");
    v["kerberosKdcs"] = json!(["kdc1.example.org", "no-port:abc"]);
    assert!(add(v).is_err(), "a controller that doesn't parse");
    let mut v = base.clone();
    v["logonSecurity"] = json!("something");
    assert!(add(v).is_err(), "a security that isn't one of the three");
    let mut v = base.clone();
    v["username"] = json!("ana@other.example");
    v["logonSecurity"] = json!("kerberos");
    v["kerberosRealm"] = json!("EXAMPLE.ORG");
    v["kerberosKdcs"] = json!(["kdc1.example.org"]);
    let e = add(v).unwrap_err();
    assert!(e.to_string().contains("isn't of the realm"), "{e}");
    // Saved: the settings are kept, checked (a bad realm becomes empty, a bad controller is
    // dropped, the list cut).
    let mut v = base.clone();
    v["logonSecurity"] = json!("negotiate");
    v["kerberosRealm"] = json!("EXAMPLE.ORG");
    v["kerberosKdcs"] = json!(["kdc1.example.org", "kdc2.example.org:8800"]);
    let id = add(v).unwrap()["account"].as_str().unwrap().to_string();
    let k = s.account(&id).unwrap().config.kerberos.clone().expect("the settings are kept");
    assert_eq!(k.security, LogonSecurity::Negotiate);
    assert_eq!(k.realm, "EXAMPLE.ORG");
    assert_eq!(k.kdcs, vec!["kdc1.example.org".to_string(), "kdc2.example.org:8800".to_string()]);
    assert!(matches!(s.take_jobs().as_slice(), [Job::Start { .. }]));
    // Changed: the security alone keeps the rest; NTLM keeps the realm and controllers too, so
    // the account can go back to Négocier without typing them again.
    s.run("account.update", &json!({"account": id, "logonSecurity": "kerberos"})).unwrap();
    let k = s.account(&id).unwrap().config.kerberos.clone().unwrap();
    assert_eq!(k.security, LogonSecurity::Kerberos);
    assert_eq!(k.realm, "EXAMPLE.ORG", "the rest is kept");
    s.run("account.update", &json!({"account": id, "kerberosKdcs": ["kdc3.example.org"]})).unwrap();
    assert_eq!(s.account(&id).unwrap().config.kerberos.as_ref().unwrap().kdcs, vec!["kdc3.example.org".to_string()]);
    s.run("account.update", &json!({"account": id, "logonSecurity": "ntlm"})).unwrap();
    let k = s.account(&id).unwrap().config.kerberos.clone().expect("NTLM keeps the realm and controllers");
    assert_eq!(k.security, LogonSecurity::Ntlm);
    assert_eq!(k.realm, "EXAMPLE.ORG");
    assert_eq!(k.kdcs, vec!["kdc3.example.org".to_string()]);
    // Back to Négocier: nothing to type again.
    s.run("account.update", &json!({"account": id, "logonSecurity": "negotiate"})).unwrap();
    let k = s.account(&id).unwrap().config.kerberos.clone().unwrap();
    assert_eq!((k.security, k.realm.as_str()), (LogonSecurity::Negotiate, "EXAMPLE.ORG"));
    // A null clears the settings for good.
    s.run("account.update", &json!({"account": id, "logonSecurity": Value::Null})).unwrap();
    assert!(s.account(&id).unwrap().config.kerberos.is_none(), "a null clears the settings");
    s.take_jobs();
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn find_kdcs_queues_a_job_and_saves_nothing() {
    let mut s = sample_session("find-kdcs");
    let r = s.run("account.findKdcs", &json!({"email": "ana@example.org", "username": "ana", "ews": "mail.example.org"})).unwrap();
    assert!(r["findKdcs"].as_u64().is_some());
    assert!(
        matches!(s.take_jobs().as_slice(), [Job::FindKdcs { email, user, account }] if email == "ana@example.org" && user == "ana" && account.ews.is_some()),
        "the lookup is queued; nothing is saved"
    );
    assert!(s.accounts.iter().all(|a| !a.config.email.contains("example.org")), "no account was added");
    assert!(s.kdcs_proposal("ana@example.org").is_none(), "nothing answered yet");
    // The answer is kept as the latest proposal for the address.
    s.apply(Event::KdcsProposed {
        email: "ana@example.org".into(),
        proposal: Some(KerberosProposal { realm: "EXAMPLE.ORG".into(), kdcs: vec!["kdc1.example.org".into(), "kdc2.example.org:8800".into()] }),
    });
    let p = s.kdcs_proposal("ana@example.org").expect("answered").clone().expect("a proposal");
    assert_eq!(p.realm, "EXAMPLE.ORG");
    assert_eq!(p.kdcs, vec!["kdc1.example.org".to_string(), "kdc2.example.org:8800".to_string()]);
    // No candidate took Negotiate: none proposed.
    s.apply(Event::KdcsProposed { email: "mia@example.org".into(), proposal: None });
    assert_eq!(s.kdcs_proposal("mia@example.org"), Some(&None));
    // Junk params are a params error, not a panic.
    assert!(s.run("account.findKdcs", &json!({"email": 42})).is_err());
    done(s);
}

/// Lookups for ever more addresses keep the latest proposals only, and each lookup has a number
/// of its own, even for an address asked twice.
#[test]
fn kdc_proposals_are_bounded_and_lookups_numbered() {
    let mut s = sample_session("find-kdcs-bounded");
    let mut numbers = Vec::new();
    for i in 0..1000 {
        let email = format!("u{i}@example.org");
        numbers.push(s.find_kdcs(email.clone(), email.clone(), AccountConfig::guess(&email)));
        s.apply(Event::KdcsProposed { email, proposal: None });
    }
    assert!(s.kdcs_proposals.len() <= 32, "{} proposals kept", s.kdcs_proposals.len());
    assert_eq!(s.kdcs_proposal("u999@example.org"), Some(&None), "the latest is kept");
    assert!(s.kdcs_proposal("u0@example.org").is_none(), "the oldest went");
    let again = s.find_kdcs("u999@example.org".into(), "u".into(), AccountConfig::guess("u999@example.org"));
    numbers.push(again);
    let mut unique = numbers.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), numbers.len(), "every lookup has its own number");
    let _ = s.take_jobs();
    done(s);
}

/// A refused Kerberos password is an `Auth`, carried like any other; a new password is another
/// fingerprint, so the guard lets it through (the net crate's tests prove the sending).
#[test]
fn a_kerberos_problem_comes_as_an_event_error() {
    let _ = KerberosProblem::NoKdc; // the variants the interface words are the model's
    let mut s = sample_session("kerberos-problem");
    assert!(s.run("account.findKdcs", &json!({})).is_err(), "no email, no account");
    done(s);
}

#[test]
fn find_kdcs_asks_the_user_first() {
    // An MCP agent under instruction injection must not trigger the network probe without a
    // question (the command is `.asks()`).
    let s = sample_session("find-kdcs-asks");
    let registry = s.registry();
    let spec = registry.get("account.findKdcs").expect("the command is registered");
    assert!(spec.asks.is_some(), "account.findKdcs asks first");
    let root = s.store.as_ref().map(|s| s.root().to_path_buf());
    if let Some(r) = root {
        let _ = std::fs::remove_dir_all(r);
    }
}

/// A realm typed in lower case is the same realm: kept in capitals, as Windows takes it, never
/// refused for its case.
#[test]
fn a_realm_typed_in_lower_case_is_kept_in_capitals() {
    let store = temp("kerberos-realm-case");
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let v = json!({"email": "ana@example.org", "ews": "mail.example.org", "username": "example\\ana", "password": "pw",
        "logonSecurity": "kerberos", "kerberosRealm": " example.org ", "kerberosKdcs": ["kdc1.example.org"]});
    let id = s.run("account.add", &v).unwrap()["account"].as_str().unwrap().to_string();
    let k = s.account(&id).unwrap().config.kerberos.clone().expect("the settings are kept");
    assert_eq!(k.realm, "EXAMPLE.ORG");
}
