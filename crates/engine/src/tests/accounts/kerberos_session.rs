// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of an Exchange account that signs in with this computer's session (Kerberos): what
//! `account.add` / `account.update` take and refuse, and that no password is ever asked for it.
//! All names are fabricated.
#![cfg(any(windows, target_os = "linux", target_os = "freebsd"))]

use super::*;
use quatrelle_model::SyncStatus;
use quatrelle_model::addr::kerberos::LogonSecurity;

fn opened(name: &str) -> Session {
    Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0))
}

fn done(s: Session) {
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    drop(s);
    let _ = std::fs::remove_dir_all(root);
}

fn added(s: &mut Session, v: &Value) -> String {
    s.run("account.add", v).unwrap()["account"].as_str().unwrap().to_string()
}

/// Added with its address alone: no password asked for, none given to the network side; the
/// settings are still there when the accounts are read again.
#[test]
fn an_account_is_added_without_a_password() {
    let mut s = opened("kerb-session-add");
    let v = json!({"email": "ana@example.org", "ews": "mail.example.org", "logonSecurity": "session"});
    s.run("account.check", &v).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::CheckAccount { password: None, .. })));
    let id = added(&mut s, &v);
    let config = s.account(&id).unwrap().config.clone();
    assert!(config.signs_in_with_session(), "{:?}", config.kerberos);
    assert_eq!(config.kerberos.as_ref().unwrap().security, LogonSecurity::Kerberos);
    assert!(matches!(s.take_jobs().as_slice(), [Job::Start { password: None, .. }]));
    let again = Session::open(s.store.clone(), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(again.account(&id).unwrap().config.signs_in_with_session());
    // With Autodiscover too.
    let auto = added(&mut s, &json!({"email": "zoe@example.org", "ews": true, "logonSecurity": "session"}));
    assert!(s.account(&auto).unwrap().config.signs_in_with_session());
    drop(again);
    done(s);
}

/// A password given with it is refused, not left unused; so are an address in plain http, and an
/// account that isn't on an Exchange server.
#[test]
fn what_does_not_go_with_it_is_refused() {
    let mut s = opened("kerb-session-refused");
    let base = json!({"email": "ana@example.org", "ews": "mail.example.org", "logonSecurity": "session"});
    let with = |k: &str, to: Value| {
        let mut v = base.clone();
        v[k] = to;
        v
    };
    for (v, why) in [
        (with("password", json!("pw")), "password"),
        (with("ews", json!("http://mail.example.org/EWS/Exchange.asmx")), "https"),
        (with("ews", json!("http://127.0.0.1/EWS/Exchange.asmx")), "https"),
        (with("ews", json!("ftp://mail.example.org/EWS/Exchange.asmx")), "https"),
    ] {
        for command in ["account.add", "account.check"] {
            let e = s.run(command, &v).unwrap_err().to_string();
            assert!(e.contains(why), "{command} {v}: {e}");
        }
    }
    assert!(s.take_jobs().is_empty());
    // Over IMAP there's nothing to sign in to this way: the password is asked for as ever.
    let v = json!({"email": "ana@example.org", "imapHost": "imap.example.org", "smtpHost": "smtp.example.org", "logonSecurity": "session"});
    assert!(s.run("account.add", &v).unwrap_err().to_string().contains("`password` is required"));

    let id = added(&mut s, &base);
    s.take_jobs();
    for (command, v) in [
        ("account.setPassword", json!({"account": id, "password": "pw"})),
        ("account.update", json!({"account": id, "password": "pw"})),
        ("account.update", json!({"account": id, "ews": "http://mail.example.org/EWS/Exchange.asmx"})),
        ("account.signIn", json!({"account": id})),
    ] {
        assert!(s.run(command, &v).is_err(), "{command} {v}");
    }
    assert!(s.take_jobs().is_empty());
    assert_eq!(s.account(&id).unwrap().config.ews.as_deref(), Some("https://mail.example.org/EWS/Exchange.asmx"));
    done(s);
}

/// An account goes over to the session and back: the password kept is forgotten and it starts
/// again without one; the realm and the controllers typed before are still there on the way back.
#[test]
fn an_account_goes_over_to_the_session_and_back() {
    let mut s = opened("kerb-session-switch");
    let id = added(
        &mut s,
        &json!({"email": "ana@example.org", "ews": "mail.example.org", "username": "ana", "password": "pw",
            "logonSecurity": "negotiate", "kerberosRealm": "EXAMPLE.ORG", "kerberosKdcs": ["kdc1.example.org"]}),
    );
    s.take_jobs();
    let forgotten_and_started = |s: &mut Session| {
        let jobs = s.take_jobs();
        assert!(matches!(jobs.as_slice(), [Job::ForgetSignIn { .. }, Job::Start { password: None, .. }]), "{jobs:?}");
    };
    s.run("account.update", &json!({"account": id, "logonSecurity": "session"})).unwrap();
    forgotten_and_started(&mut s);
    // Something else changed: still on the session, a login name of another realm no matter.
    s.run("account.update", &json!({"account": id, "username": "ana@other.example"})).unwrap();
    s.run("account.update", &json!({"account": id, "kerberosRealm": "EXAMPLE.ORG", "username": "ana"})).unwrap();
    assert!(s.account(&id).unwrap().config.signs_in_with_session());
    s.take_jobs();
    for back in ["ntlm", "negotiate"] {
        s.run("account.update", &json!({"account": id, "logonSecurity": back})).unwrap();
        forgotten_and_started(&mut s);
        let k = s.account(&id).unwrap().config.kerberos.clone().unwrap();
        assert!(!k.session);
        assert_eq!((k.realm.as_str(), k.kdcs.len()), ("EXAMPLE.ORG", 1));
        s.run("account.update", &json!({"account": id, "logonSecurity": "session"})).unwrap();
        forgotten_and_started(&mut s);
    }
    done(s);
}

/// No window asks for its password, even were the network side to say one is needed; back on a
/// password, it's asked for, though it was once before.
#[test]
fn its_password_is_never_asked_for() {
    let mut s = opened("kerb-session-never-asked");
    let id = added(&mut s, &json!({"email": "ana@example.org", "ews": "mail.example.org", "username": "ana", "password": "pw"}));
    let needs = || Event::Status { account: id.clone(), status: SyncStatus::NeedsPassword { error: String::new() } };
    s.apply(needs());
    assert_eq!(std::mem::take(&mut s.ask_password), vec![id.clone()]);
    s.run("account.update", &json!({"account": id, "logonSecurity": "session"})).unwrap();
    s.apply(needs());
    assert!(s.ask_password.is_empty());
    s.run("account.update", &json!({"account": id, "logonSecurity": "ntlm"})).unwrap();
    s.apply(needs());
    assert_eq!(s.ask_password, vec![id.clone()]);
    done(s);
}
