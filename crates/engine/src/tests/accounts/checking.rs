// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's settings checked before it's added or its servers are saved (Connect and Save
//! in its windows): the account as it would be, checked by the network layer, nothing added.

use super::*;
use quatrelle_model::{Checked, CheckedAt};

fn session(name: &str) -> Session {
    Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0))
}

/// The check is of the account `account.add` would add, with the password typed, and adds
/// nothing; its answer is kept when it's the latest, and an older one isn't heard.
#[test]
fn a_new_account_is_checked_as_it_would_be_added() {
    let mut s = session("check-new");
    let params = json!({
        "email": "riley@studio.example", "password": "pw", "imapHost": "mail.studio.example", "imapPort": 993, "imapSecurity": "tls",
        "smtpHost": "mail.studio.example", "smtpPort": 465, "smtpSecurity": "tls", "smtpUsername": "sender", "smtpPassword": "its-own",
    });
    let first = s.run("account.check", &params).unwrap()["check"].as_u64().unwrap();
    assert!(s.accounts.is_empty(), "nothing added");
    let jobs = s.take_jobs();
    let checked = jobs.iter().find_map(|j| match j {
        Job::CheckAccount { check, account, password, smtp_password } => Some((*check, account.clone(), password.clone(), smtp_password.clone())),
        _ => None,
    });
    let Some((check, account, password, smtp_password)) = checked else { panic!("{jobs:?}") };
    assert_eq!(check, first);
    assert_eq!((account.email.as_str(), account.imap.host.as_str(), account.smtp.port), ("riley@studio.example", "mail.studio.example", 465));
    assert_eq!(account.smtp_username.as_deref(), Some("sender"));
    assert_eq!((password.map(|p| p.into_string()), smtp_password.map(|p| p.into_string())), (Some("pw".to_string()), Some("its-own".to_string())));
    assert!(!jobs.iter().any(|j| matches!(j, Job::Start { .. })), "nothing started: {jobs:?}");
    assert_eq!(s.account_check().map(|c| (c.check, c.done())), Some((first, false)));
    // The job never says the password, in a log or anywhere it's written.
    assert!(!format!("{jobs:?}").contains("its-own") && !serde_json::to_string(&jobs).unwrap().contains("its-own"));

    // Asked again: the first answer is no longer heard.
    let second = s.run("account.check", &params).unwrap()["check"].as_u64().unwrap();
    s.apply(Event::AccountChecked { check: first, incoming: Checked::Ok, outgoing: Checked::Ok });
    assert!(!s.account_check().unwrap().done());
    let refused = Checked::Failed { error: "sign-in failed: no".into(), at: CheckedAt::Password };
    s.apply(Event::AccountChecked { check: second, incoming: refused, outgoing: Checked::Ok });
    let c = s.account_check().unwrap();
    assert!(c.done() && !c.passed() && !c.may_add_anyway(), "a refused password is never added anyway");
    s.forget_account_check();
    assert!(s.account_check().is_none());

    // What add would refuse, the check refuses: no password.
    assert!(s.run("account.check", &json!({"email": "riley@studio.example"})).is_err());
}

/// A server that may only be down for now can be added anyway; one checked fine passes; a
/// certificate refused never is.
#[test]
fn what_may_not_be_the_settings_can_be_added_anyway() {
    let mut s = session("check-anyway");
    let ask =
        |s: &mut Session| s.run("account.check", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["check"].as_u64().unwrap();
    let check = ask(&mut s);
    let down = Checked::Failed { error: "network: nothing answered".into(), at: CheckedAt::Port };
    s.apply(Event::AccountChecked { check, incoming: down.clone(), outgoing: Checked::Ok });
    assert!(s.account_check().unwrap().may_add_anyway());
    let check = ask(&mut s);
    let certificate = Checked::Failed { error: "The certificate shows is for other names".into(), at: CheckedAt::Certificate };
    s.apply(Event::AccountChecked { check, incoming: down, outgoing: certificate });
    assert!(!s.account_check().unwrap().may_add_anyway(), "a certificate refused is never added anyway");
    let check = ask(&mut s);
    s.apply(Event::AccountChecked { check, incoming: Checked::Ok, outgoing: Checked::Skipped });
    assert!(s.account_check().unwrap().passed() && !s.account_check().unwrap().may_add_anyway());
}

/// An account's changed servers are checked before they're saved: with the password kept for
/// it (none given), or a new one; nothing's saved.
#[test]
fn changed_servers_are_checked_before_they_are_saved() {
    let mut s = session("check-changed");
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    s.run("account.check", &json!({"account": id, "imapHost": "imap.other.example", "imapPort": 143, "imapSecurity": "starttls"})).unwrap();
    let jobs = s.take_jobs();
    assert!(
        jobs.iter()
            .any(|j| matches!(j, Job::CheckAccount { account, password: None, .. } if account.id == id && account.imap.host == "imap.other.example")),
        "{jobs:?}"
    );
    assert_ne!(s.account(&id).unwrap().config.imap.host, "imap.other.example", "not saved");
    s.run("account.check", &json!({"account": id, "password": "new"})).unwrap();
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::CheckAccount { password: Some(p), .. } if p.0.as_str() == "new")), "{jobs:?}");
    // The sample mailbox has no servers to check.
    assert!(s.run("account.check", &json!({"account": "nobody"})).is_err());
}

/// Servers found through DNS alone get no password from a check either, until the user has
/// confirmed them: the check refuses what `account.add` refuses.
#[test]
fn servers_found_through_dns_alone_are_confirmed_before_they_are_checked() {
    let mut s = session("check-found");
    let mut found = quatrelle_model::AccountConfig::guess("zoe@studio.example");
    found.imap.host = "imap.elsewhere.example".into();
    found.smtp.host = "smtp.elsewhere.example".into();
    s.run("account.discover", &json!({"email": "zoe@studio.example"})).unwrap();
    s.apply(Event::Discovered { email: "zoe@studio.example".into(), config: Some(Box::new(found)), source: "DNS".into(), unverified: true });
    s.take_jobs();
    let params = json!({"email": "zoe@studio.example", "password": "pw", "imapHost": "imap.elsewhere.example", "smtpHost": "smtp.elsewhere.example"});
    assert!(s.run("account.check", &params).is_err());
    assert!(s.take_jobs().is_empty() && s.account_check().is_none(), "nothing checked");
    let mut confirmed = params;
    confirmed["serversConfirmed"] = json!(true);
    s.run("account.check", &confirmed).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::CheckAccount { .. })));
}
