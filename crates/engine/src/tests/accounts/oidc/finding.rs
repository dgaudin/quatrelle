// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `account.findSignInPage`: one search at a time, an answer heard only for the address it was
//! asked for, and nothing set by it; and an account's check left.

use super::*;

const PAGE: &str = "https://auth.example.org/realms/exemple";

fn found(find: u64, email: &str, issuer: Option<&str>) -> Event {
    Event::SignInPageFound { find, email: email.into(), issuer: issuer.map(str::to_string), password: true }
}

fn ask(s: &mut Session, email: &str) -> Value {
    s.run("account.findSignInPage", &json!({"email": email})).unwrap()
}

/// Asked once for an address, then answered: the page, the client ID usually registered (never
/// the server's), its host, and the address's domain when it isn't on it. No account changes.
#[test]
fn a_page_is_asked_for_once_and_told() {
    let mut s = session("page-find");
    let accounts = s.accounts.len();
    assert_eq!(ask(&mut s, " Ana@Example.org "), json!({"pending": true}));
    let find = match s.take_jobs().as_slice() {
        [Job::FindSignInPage { find, email }] if email == "ana@example.org" => *find,
        other => panic!("one search: {other:?}"),
    };
    assert_eq!(ask(&mut s, "ana@example.org"), json!({"pending": true}));
    assert!(s.take_jobs().is_empty(), "asked once");
    s.apply(found(find, "ana@example.org", Some(PAGE)));
    let on = json!({"found": true, "issuer": PAGE, "clientId": "quatrelle", "host": "auth.example.org", "off": null, "imitates": false});
    assert_eq!(ask(&mut s, "ana@example.org"), on);
    assert!(s.take_jobs().is_empty(), "known: not asked again");
    assert_eq!(s.run("account.findSignInPage", &json!({"email": "ana@example.org", "again": true})).unwrap(), json!({"pending": true}));
    let Some(Job::FindSignInPage { find, .. }) = s.take_jobs().pop() else { panic!("asked anew") };
    s.apply(found(find, "ana@example.org", Some("https://login.example.net/realms/exemple")));
    let off = json!({"found": true, "issuer": "https://login.example.net/realms/exemple", "clientId": "quatrelle", "host": "login.example.net", "off": "example.org", "imitates": false});
    assert_eq!(ask(&mut s, "ana@example.org"), off, "off the address's domain: said");
    assert_eq!(s.accounts.len(), accounts);
    assert!(s.run("account.findSignInPage", &json!({"email": "nobody"})).is_err() && s.run("account.findSignInPage", &json!({"email": 4})).is_err());
    done(s);
}

/// A page is the only way in when its server takes no password: said for that address alone, and
/// never when there's no page.
#[test]
fn a_page_whose_server_takes_no_password_is_the_only_way_in() {
    let mut s = session("page-alone");
    for (email, issuer, password, alone) in
        [("ana@example.org", Some(PAGE), false, true), ("bob@example.org", Some(PAGE), true, false), ("cleo@example.org", None, false, false)]
    {
        assert!(!s.sign_in_page_alone(email), "not known yet");
        let find = s.find_sign_in_page(email);
        s.apply(Event::SignInPageFound { find, email: email.into(), issuer: issuer.map(str::to_string), password });
        assert_eq!(s.sign_in_page_alone(email), alone, "{email}");
    }
    assert!(s.sign_in_page_alone(" Ana@Example.org ") && !s.sign_in_page_alone("other@example.org"));
    s.find_sign_in_page("ana@example.org");
    assert!(!s.sign_in_page_alone("ana@example.org"), "looked for anew");
    done(s);
}

/// An answer to a search that was left, for another address or another number, is never heard.
#[test]
fn an_answer_for_another_address_is_thrown_away() {
    let mut s = session("page-other");
    ask(&mut s, "ana@example.org");
    ask(&mut s, "bob@example.org");
    let finds: Vec<u64> = s.take_jobs().iter().filter_map(|j| if let Job::FindSignInPage { find, .. } = j { Some(*find) } else { None }).collect();
    let [first, second] = finds.as_slice() else { panic!("two searches") };
    assert_eq!(s.sign_in_page_sought(), Some("bob@example.org"), "the last address's");
    s.apply(found(*first, "ana@example.org", Some(PAGE)));
    assert_eq!(s.sign_in_page("ana@example.org"), None, "the search left");
    s.apply(found(*first, "bob@example.org", Some(PAGE)));
    s.apply(found(*second, "ana@example.org", Some(PAGE)));
    s.apply(found(*second + 1, "bob@example.org", Some(PAGE)));
    assert_eq!((s.sign_in_page("bob@example.org"), s.sign_in_page("ana@example.org")), (None, None), "neither its number nor its address alone");
    s.apply(found(*second, "bob@example.org", None));
    assert_eq!((s.sign_in_page("bob@example.org"), s.sign_in_page_sought()), (Some(None), None));
    // Left altogether: the network layer is told, once.
    ask(&mut s, "cleo@example.org");
    let Some(Job::FindSignInPage { find, .. }) = s.take_jobs().pop() else { panic!("asked") };
    s.run("account.findSignInPage", &json!({"stop": true})).unwrap();
    s.run("account.findSignInPage", &json!({"stop": true})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::StopFindingSignInPage]));
    s.apply(found(find, "cleo@example.org", Some(PAGE)));
    assert_eq!(s.sign_in_page("cleo@example.org"), None);
    done(s);
}

/// Answers for ever more addresses keep the latest only.
#[test]
fn the_pages_kept_are_bounded() {
    let mut s = session("page-bounded");
    for i in 0..200 {
        let email = format!("u{i}@example.org");
        let find = s.find_sign_in_page(&email);
        s.apply(found(find, &email, None));
    }
    let kept = (0..200).filter(|i| s.sign_in_page(&format!("u{i}@example.org")).is_some()).count();
    assert_eq!((kept, s.sign_in_page("u199@example.org")), (32, Some(None)));
    s.take_jobs();
    done(s);
}

/// An account that signs in with its password, and one that signs in on a page, are the
/// same whatever page is found for their address.
#[test]
fn an_account_that_is_set_never_changes_for_a_page_found() {
    let mut s = session("page-set");
    s.run("account.add", &json!({"email": "bob@example.org", "ews": "mail.example.org", "password": "pw"})).unwrap();
    s.run("account.add", &oidc_params("ana@example.org")).unwrap();
    let before: Vec<_> = s.accounts.iter().map(|a| a.config.clone()).collect();
    s.take_jobs();
    for email in ["bob@example.org", "ana@example.org"] {
        let find = s.find_sign_in_page(email);
        s.apply(found(find, email, Some("https://login.example.net/realms/other")));
    }
    let after: Vec<_> = s.accounts.iter().map(|a| a.config.clone()).collect();
    assert_eq!(before, after);
    assert!(s.take_jobs().iter().all(|j| matches!(j, Job::FindSignInPage { .. })), "nothing started, nothing signed in");
    done(s);
}

/// A check left: the network layer is told its number, and what it says later isn't heard; one that
/// is done is told too (the sign-in it made goes), and with none nothing is said.
#[test]
fn a_check_left_is_no_longer_heard() {
    let mut s = session("page-check");
    s.run("account.stopCheck", &json!({})).unwrap();
    assert!(s.take_jobs().is_empty());
    let mut params = oidc_params("ana@example.org");
    params["password"] = json!("typed-before");
    let check = s.run("account.check", &params).unwrap()["check"].as_u64().unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::CheckAccount { password: None, .. }]), "no password goes where a page signs in");
    s.run("account.stopCheck", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::StopCheck { check: c }] if *c == check));
    s.apply(Event::AccountChecked { check, incoming: quatrelle_model::Checked::Ok, outgoing: quatrelle_model::Checked::Skipped });
    assert!(s.account_check().is_none(), "what it says later isn't heard");
    let check = s.run("account.check", &oidc_params("ana@example.org")).unwrap()["check"].as_u64().unwrap();
    s.take_jobs();
    s.apply(Event::AccountChecked { check, incoming: quatrelle_model::Checked::Ok, outgoing: quatrelle_model::Checked::Skipped });
    s.run("account.stopCheck", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::StopCheck { check: c }] if *c == check), "over, its window closed");
    done(s);
}
