// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the organisation's sign-in page looked for as an Exchange account is added (its
//! host shown, the browser opened by a click on it alone, a password or a page typed by hand
//! instead), and in an account's settings, where nothing changes until the box is ticked.

use egui::accesskit::{Live, Role};
use quatrelle_engine::model::addr::kerberos::LogonSecurity;
use quatrelle_engine::model::{Checked, CheckedAt, Job};

use super::*;
use crate::tests::pictures::raster::Screen;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1400.0);
const PAGE: &str = "https://auth.example.org/realms/exemple";
const LOOKING: &str = "Looking for your organisation's sign-in page…";
const GO: &str = "Sign in on this page";
const BY_PASSWORD: &str = "Use a password";

/// The app with its jobs kept, and what a screen reader hears.
fn started(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, Handed) {
    let (mut a, dir) = app(name);
    let handed: Handed = Default::default();
    a.backend = Box::new(Recorder(handed.clone()));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    (a, dir, ctx, handed)
}

/// What is written in the window now, the texts one a line; none of them cut short.
fn texts(ctx: &egui::Context, a: &mut MailApp) -> String {
    let mut all = Vec::new();
    for s in frame_shapes(ctx, a, vec![], SIZE) {
        if let egui::Shape::Text(t) = s {
            all.push(t.galley.text().to_string());
        }
    }
    all.join("\n")
}

/// The Add account window for `email`, an Exchange server chosen, once it has settled.
fn adding(ctx: &egui::Context, a: &mut MailApp, email: &str) {
    let mut d = Dialog::add_account_with(email, true);
    if let Dialog::AddAccount(f) = &mut d {
        f.ews = true;
    }
    a.ui.dialog = Some(d);
    for _ in 0..4 {
        frame_sized(ctx, a, vec![], SIZE);
    }
}

fn form(a: &mut MailApp) -> &mut crate::dialogs::AccountForm {
    match a.ui.dialog.as_mut() {
        Some(Dialog::AddAccount(f)) => f,
        _ => panic!("the Add account window is closed"),
    }
}

/// The searches handed to the network layer: each one's number and address.
fn searches(handed: &Handed) -> Vec<(u64, String)> {
    handed.borrow().iter().filter_map(|j| if let Job::FindSignInPage { find, email } = j { Some((*find, email.clone())) } else { None }).collect()
}

fn checks(handed: &Handed) -> Vec<(quatrelle_engine::model::AccountConfig, bool)> {
    let checked = |j: &Job| match j {
        Job::CheckAccount { account, password, .. } => Some((account.clone(), password.is_some())),
        _ => None,
    };
    handed.borrow().iter().filter_map(checked).collect()
}

/// The network layer's answer to the last search, its server taking a password too.
fn answered(ctx: &egui::Context, a: &mut MailApp, handed: &Handed, issuer: Option<&str>) {
    told_of(ctx, a, handed, issuer, true);
}

fn told_of(ctx: &egui::Context, a: &mut MailApp, handed: &Handed, issuer: Option<&str>, password: bool) {
    let (find, email) = searches(handed).pop().expect("a search");
    a.session.apply(MailEvent::SignInPageFound { find, email, issuer: issuer.map(str::to_string), password });
    for _ in 0..3 {
        frame_sized(ctx, a, vec![], SIZE);
    }
}

fn press(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    let Some(at) = settled_text_at(ctx, a, name, SIZE) else { panic!("no {name}: {}", texts(ctx, a)) };
    click_at(ctx, a, at, 1, SIZE);
}

fn key(k: Key) -> Vec<Event> {
    let on = |pressed| Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    vec![on(true), on(false)]
}

/// A page found: looked for once, before any password is asked; shown with its host and
/// the client ID usually registered; and the browser opens by the click alone, not by Enter.
#[test]
fn a_page_found_is_proposed_first_and_waits_for_the_click() {
    let (mut a, dir, ctx, handed) = started("page-proposed");
    adding(&ctx, &mut a, "Ana@example.org");
    assert_eq!(searches(&handed).iter().map(|(_, e)| e.as_str()).collect::<Vec<_>>(), ["ana@example.org"], "looked for once");
    let seen = texts(&ctx, &mut a);
    assert!(seen.contains(LOOKING) && !seen.lines().any(|l| l == "Password"), "no password asked before: {seen}");
    assert!(seen.contains(BY_PASSWORD), "nothing is held up: {seen}");

    answered(&ctx, &mut a, &handed, Some(PAGE));
    let seen = texts(&ctx, &mut a);
    assert!(seen.contains("You are going to sign in on auth.example.org"), "{seen}");
    assert!(seen.contains(GO) && seen.contains(BY_PASSWORD) && seen.contains("Application (client) ID") && seen.contains("quatrelle"), "{seen}");
    assert!(!seen.contains(LOOKING) && !seen.contains("your address's domain") && !seen.lines().any(|l| l == "Password"), "{seen}");
    // Typed by hand all the same: the box is there.
    assert!(seen.contains("Sign in on your organisation's own page (OpenID Connect)"), "{seen}");
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, key(Key::Enter), SIZE);
    }
    assert!(checks(&handed).is_empty(), "Enter opened the browser");
    assert_eq!(searches(&handed).len(), 1, "looked for once");

    press(&ctx, &mut a, GO);
    let asked = checks(&handed);
    let [(account, false)] = asked.as_slice() else { panic!("one check, without a password: {}", asked.len()) };
    assert_eq!((account.oidc(), account.oauth.as_deref()), (Some((PAGE, "quatrelle")), Some("oidc")));
    let _ = std::fs::remove_dir_all(dir);
}

/// The browser waited for: what to do when its page shows an error is said, and Cancel
/// (or Escape) goes back to the client ID, selected; the next check has what's typed over it.
#[test]
fn cancel_goes_back_to_the_client_id_selected() {
    let (mut a, dir, ctx, handed) = started("page-cancel");
    for by_escape in [false, true] {
        handed.borrow_mut().clear();
        adding(&ctx, &mut a, "ana@example.org");
        answered(&ctx, &mut a, &handed, Some(PAGE));
        press(&ctx, &mut a, GO);
        let seen = texts(&ctx, &mut a);
        assert!(seen.contains("Finish signing in in your browser, on auth.example.org.") && seen.contains("If the page shows an error"), "{seen}");
        assert!(!seen.contains(GO), "{seen}");
        if by_escape {
            frame_sized(&ctx, &mut a, key(Key::Escape), SIZE);
        } else {
            press(&ctx, &mut a, "Cancel");
        }
        for _ in 0..3 {
            frame_sized(&ctx, &mut a, vec![], SIZE);
        }
        assert!(handed.borrow().iter().any(|j| matches!(j, Job::StopCheck { .. })), "the wait goes on");
        assert!(texts(&ctx, &mut a).contains(GO), "back to the page");
        frame_sized(&ctx, &mut a, vec![Event::Text("mail-app".into())], SIZE);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        assert_eq!(form(&mut a).oidc_client_id, "mail-app", "typed over what was selected");
        press(&ctx, &mut a, GO);
        assert_eq!(checks(&handed).last().and_then(|(c, _)| c.oidc().map(|(_, id)| id.to_string())).as_deref(), Some("mail-app"));
        press(&ctx, &mut a, "Cancel");
        press(&ctx, &mut a, "Cancel");
        assert!(a.ui.dialog.is_none(), "the next Cancel closes");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The page over, and its server not answering: the window closed then, by Cancel or Escape, the
/// sign-in made in the browser doesn't wait for an account that isn't added.
#[test]
fn closed_once_checked_the_sign_in_made_goes() {
    use quatrelle_engine::model::{Checked, CheckedAt};
    let (mut a, dir, ctx, handed) = started("page-closed-checked");
    for by_escape in [false, true] {
        adding(&ctx, &mut a, "ana@example.org");
        answered(&ctx, &mut a, &handed, Some(PAGE));
        press(&ctx, &mut a, GO);
        let check = a.session.account_check().unwrap().check;
        let failed = Checked::Failed { error: "the server doesn't answer".into(), at: CheckedAt::Server };
        a.session.apply(MailEvent::AccountChecked { check, incoming: failed, outgoing: Checked::Skipped });
        for _ in 0..3 {
            frame_sized(&ctx, &mut a, vec![], SIZE);
        }
        handed.borrow_mut().clear();
        if by_escape {
            frame_sized(&ctx, &mut a, key(Key::Escape), SIZE);
        } else {
            press(&ctx, &mut a, "Cancel");
        }
        for _ in 0..3 {
            frame_sized(&ctx, &mut a, vec![], SIZE);
        }
        assert!(a.ui.dialog.is_none(), "closed");
        assert!(handed.borrow().iter().any(|j| matches!(j, Job::StopCheck { check: c } if *c == check)), "by Escape: {by_escape}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// What the check says after the page (it couldn't be reached, someone else signed in) is said
/// there, the page still proposed.
#[test]
fn a_page_that_fails_is_said_and_proposed_again() {
    let (mut a, dir, ctx, handed) = started("page-fails");
    adding(&ctx, &mut a, "ana@example.org");
    answered(&ctx, &mut a, &handed, Some(PAGE));
    press(&ctx, &mut a, GO);
    let check = a.session.account_check().map(|c| c.check).unwrap();
    let error = "sign-in failed: the sign-in page signed in bob@example.org, not ana@example.org".to_string();
    a.session.apply(MailEvent::AccountChecked { check, incoming: Checked::Failed { error, at: CheckedAt::Password }, outgoing: Checked::Skipped });
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let seen = texts(&ctx, &mut a);
    assert!(seen.contains("signed in bob@example.org") && seen.contains(GO), "{seen}");
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, key(Key::Enter), SIZE);
    }
    assert_eq!(checks(&handed).len(), 1, "Enter opened the browser again");
    let _ = std::fs::remove_dir_all(dir);
}

/// A page off the address's domain says so, one made to look like it says that, and a
/// long host is shown whole; each can be gone on to.
#[test]
fn a_page_off_the_addresss_domain_is_said_to_be() {
    let (mut a, dir, ctx, handed) = started("page-off");
    let long = format!("auth.example.org.{}.example.net", "a".repeat(60));
    for (issuer, host, imitates) in [
        ("https://login.example.net/realms/exemple".to_string(), "login.example.net", false),
        ("https://auth.example.org.example.net/realms/exemple".into(), "auth.example.org.example.net", true),
        (format!("https://{long}/realms/exemple"), long.as_str(), true),
    ] {
        handed.borrow_mut().clear();
        adding(&ctx, &mut a, "ana@example.org");
        answered(&ctx, &mut a, &handed, Some(&issuer));
        let seen = texts(&ctx, &mut a);
        assert!(seen.contains(&format!("You are going to sign in on {host}")), "whole: {seen}");
        assert!(seen.contains("This page isn't on example.org, your address's domain."), "{seen}");
        assert_eq!(seen.contains("Its name looks like example.org"), imitates, "{host}: {seen}");
        assert!(seen.contains("The mail server of example.org announces a sign-in page"), "{seen}");
        assert!(!seen.contains("Your organisation has its own sign-in page"), "nothing says whose it is: {seen}");
        let cut = frame_shapes(&ctx, &mut a, vec![], SIZE)
            .iter()
            .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.elided && t.galley.text().contains(host)));
        assert!(!cut, "{host} is cut short");
        press(&ctx, &mut a, GO);
        assert_eq!(checks(&handed).len(), 1, "usual, so not refused");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Refused: a password instead, asked for as before, and Connect signs in with it.
#[test]
fn a_password_can_be_used_instead() {
    let (mut a, dir, ctx, handed) = started("page-refused");
    adding(&ctx, &mut a, "ana@example.org");
    answered(&ctx, &mut a, &handed, Some(PAGE));
    press(&ctx, &mut a, BY_PASSWORD);
    let seen = texts(&ctx, &mut a);
    assert!(seen.lines().any(|l| l == "Password") && !seen.contains(GO), "{seen}");
    frame_sized(&ctx, &mut a, vec![Event::Text("typed-password".into())], SIZE);
    assert_eq!(form(&mut a).password.0.as_str(), "typed-password", "ready to type in");
    press(&ctx, &mut a, "Connect");
    let asked = checks(&handed);
    let [(account, true)] = asked.as_slice() else { panic!("a check with the password: {}", asked.len()) };
    assert_eq!((account.oauth.as_deref(), account.oidc()), (None, None));
    let _ = std::fs::remove_dir_all(dir);
}

/// While the page is looked for too: a password, at once, and what the search finds later isn't
/// put in the way.
#[test]
fn a_password_can_be_used_before_the_search_ends() {
    let (mut a, dir, ctx, handed) = started("page-early");
    adding(&ctx, &mut a, "ana@example.org");
    press(&ctx, &mut a, BY_PASSWORD);
    assert!(handed.borrow().iter().any(|j| matches!(j, Job::StopFindingSignInPage)), "the search goes on");
    answered(&ctx, &mut a, &handed, Some(PAGE));
    let seen = texts(&ctx, &mut a);
    assert!(seen.lines().any(|l| l == "Password") && !seen.contains(GO) && !seen.contains(LOOKING), "{seen}");
    assert_eq!(searches(&handed).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// Nothing found: the window as it was before there was a search, no word of it; the page can
/// still be typed by hand, and Connect goes there.
#[test]
fn nothing_found_leaves_the_window_as_it_was() {
    let (mut a, dir, ctx, handed) = started("page-none");
    adding(&ctx, &mut a, "ana@example.org");
    answered(&ctx, &mut a, &handed, None);
    let seen = texts(&ctx, &mut a);
    assert!(seen.lines().any(|l| l == "Password") && !seen.contains(LOOKING) && !seen.contains(GO), "{seen}");
    assert!(!a.session.notices.iter().any(|n| n.error), "an error said");
    press(&ctx, &mut a, "Sign in on your organisation's own page (OpenID Connect)");
    assert!(form(&mut a).oidc);
    form(&mut a).oidc_issuer = "https://typed.example.org/realms/exemple".into();
    form(&mut a).oidc_client_id = "typed-id".into();
    press(&ctx, &mut a, "Connect");
    let asked = checks(&handed);
    let [(account, false)] = asked.as_slice() else { panic!("one check: {}", asked.len()) };
    assert_eq!(account.oidc(), Some(("https://typed.example.org/realms/exemple", "typed-id")));
    assert_eq!(searches(&handed).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// A page typed over the one found is the user's: the window no longer speaks of the other, and
/// Connect goes where it was typed.
#[test]
fn a_page_typed_over_the_one_found_is_the_one_used() {
    let (mut a, dir, ctx, handed) = started("page-typed-over");
    adding(&ctx, &mut a, "ana@example.org");
    answered(&ctx, &mut a, &handed, Some(PAGE));
    press(&ctx, &mut a, "Sign in on your organisation's own page (OpenID Connect)");
    let f = form(&mut a);
    assert_eq!((f.oidc_issuer.as_str(), f.oidc_client_id.as_str()), (PAGE, "quatrelle"), "filled in");
    form(&mut a).oidc_issuer = "https://typed.example.org/realms/exemple".into();
    let seen = texts(&ctx, &mut a);
    assert!(!seen.contains(GO) && !seen.contains("You are going to sign in on auth.example.org"), "{seen}");
    press(&ctx, &mut a, "Connect");
    assert_eq!(
        checks(&handed).last().and_then(|(c, _)| c.oidc().map(|(i, _)| i.to_string())).as_deref(),
        Some("https://typed.example.org/realms/exemple")
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// The address changed: nothing is looked for at each letter, the search for the
/// address before is left and its answer thrown away, and what it had filled in goes.
#[test]
fn another_address_leaves_the_search_and_what_it_found() {
    let (mut a, dir, ctx, handed) = started("page-address");
    adding(&ctx, &mut a, "ana@example.org");
    let (first, _) = searches(&handed).pop().unwrap();
    press(&ctx, &mut a, "ana@example.org");
    frame_sized(&ctx, &mut a, key(Key::End), SIZE);
    for letter in [".", "e", "x", "a", "m", "p", "l", "e"] {
        frame_sized(&ctx, &mut a, vec![Event::Text(letter.into())], SIZE);
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert_eq!(form(&mut a).email, "ana@example.org.example");
    assert_eq!(searches(&handed).len(), 1, "looked for at each letter");
    assert!(handed.borrow().iter().any(|j| matches!(j, Job::StopFindingSignInPage)), "the first goes on");
    a.session.apply(MailEvent::SignInPageFound { find: first, email: "ana@example.org".into(), issuer: Some(PAGE.into()), password: true });
    frame_sized(&ctx, &mut a, key(Key::Tab), SIZE);
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert_eq!(searches(&handed).last().map(|(_, e)| e.clone()).as_deref(), Some("ana@example.org.example"), "left: looked for");
    assert_eq!(searches(&handed).len(), 2);
    assert!(!texts(&ctx, &mut a).contains(GO), "the other address's page");
    // Found and filled in for one address, gone with it.
    answered(&ctx, &mut a, &handed, Some("https://auth.example.org.example/realms/exemple"));
    press(&ctx, &mut a, "Sign in on your organisation's own page (OpenID Connect)");
    assert!(form(&mut a).oidc && !form(&mut a).oidc_issuer.is_empty());
    press(&ctx, &mut a, "ana@example.org.example");
    frame_sized(&ctx, &mut a, vec![Event::Text("x".into())], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let f = form(&mut a);
    assert_eq!((f.oidc, f.oidc_issuer.as_str(), f.oidc_client_id.as_str()), (false, "", ""), "the other address's page is kept");
    let _ = std::fs::remove_dir_all(dir);
}

/// The address changed while its page is waited for in the browser: it no longer is, and the
/// window no longer says so.
#[test]
fn another_address_leaves_the_page_waited_for() {
    let (mut a, dir, ctx, handed) = started("page-address-waiting");
    adding(&ctx, &mut a, "ana@example.org");
    answered(&ctx, &mut a, &handed, Some(PAGE));
    press(&ctx, &mut a, GO);
    press(&ctx, &mut a, "ana@example.org");
    assert!(!handed.borrow().iter().any(|j| matches!(j, Job::StopCheck { .. })));
    frame_sized(&ctx, &mut a, vec![Event::Text("x".into())], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(handed.borrow().iter().any(|j| matches!(j, Job::StopCheck { .. })) && !texts(&ctx, &mut a).contains("in your browser"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A password typed in Quatrelle never goes with a page: not in the check, nor with the account,
/// and it's wiped from what was asked. The box it's being typed in isn't taken away either.
#[test]
fn a_password_typed_never_goes_with_the_page() {
    let (mut a, dir, ctx, handed) = started("page-password");
    adding(&ctx, &mut a, "ana@example.org");
    form(&mut a).password = "typed-before".into();
    answered(&ctx, &mut a, &handed, Some(PAGE));
    let seen = texts(&ctx, &mut a);
    assert!(seen.lines().any(|l| l == "Password") && seen.contains(GO), "{seen}");
    press(&ctx, &mut a, GO);
    let asked = checks(&handed);
    assert!(matches!(asked.as_slice(), [(_, false)]), "the password went with the page");
    assert!(crate::tests::wiped::was("typed-before"));
    assert!(form(&mut a).params().get("password").is_none(), "nor with the account");
    let _ = std::fs::remove_dir_all(dir);
}

/// A server that announces its page alone, chosen once the password was typed: the password isn't
/// asked for any more, and neither Connect nor Enter tries it, until it's asked for by its button.
#[test]
fn a_server_that_takes_no_password_isnt_given_one() {
    let (mut a, dir, ctx, handed) = started("page-alone");
    a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", true));
    (form(&mut a).advanced, form(&mut a).password) = (true, "typed-before".into());
    press(&ctx, &mut a, "Exchange server (EWS)");
    assert!(form(&mut a).ews);
    told_of(&ctx, &mut a, &handed, Some(PAGE), false);
    let seen = texts(&ctx, &mut a);
    assert!(seen.contains(GO) && seen.contains(BY_PASSWORD) && !seen.lines().any(|l| l == "Password"), "{seen}");
    press(&ctx, &mut a, "Connect");
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, key(Key::Enter), SIZE);
    }
    assert!(checks(&handed).is_empty(), "a password tried on a server that takes none");

    // Asked for all the same: as it was typed, and Connect tries it.
    press(&ctx, &mut a, BY_PASSWORD);
    assert!(texts(&ctx, &mut a).lines().any(|l| l == "Password") && form(&mut a).password.0.as_str() == "typed-before");
    press(&ctx, &mut a, "Connect");
    assert!(matches!(checks(&handed).as_slice(), [(account, true)] if account.oidc().is_none()));

    // A server that takes both: the password typed is there, and Connect goes with it.
    handed.borrow_mut().clear();
    adding(&ctx, &mut a, "bob@example.org");
    form(&mut a).password = "typed-before".into();
    told_of(&ctx, &mut a, &handed, Some(PAGE), true);
    assert!(texts(&ctx, &mut a).lines().any(|l| l == "Password"));
    press(&ctx, &mut a, "Connect");
    assert!(matches!(checks(&handed).as_slice(), [(account, true)] if account.oidc().is_none()));
    let _ = std::fs::remove_dir_all(dir);
}

/// The mail settings no provider published are IMAP's: said for that kind of server, not for an
/// Exchange or JMAP one.
#[test]
fn settings_not_published_are_said_for_imap_alone() {
    const NONE: &str = "No published settings";
    let (mut a, dir, ctx, _) = started("page-imap-words");
    a.session.discovered.insert("ana@example.org".into(), Some((None, String::new())));
    for (ews, jmap, said) in [(false, false, true), (true, false, false), (false, true, false)] {
        a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", true));
        (form(&mut a).ews, form(&mut a).jmap) = (ews, jmap);
        for _ in 0..4 {
            frame_sized(&ctx, &mut a, vec![], SIZE);
        }
        assert_eq!(texts(&ctx, &mut a).contains(NONE), said, "ews {ews}, jmap {jmap}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Nothing published for the domain and an Exchange server that answers for it: that kind of server is
/// proposed, said with where IMAP went, and its sign-in page looked for in the same breath: the
/// address is all that was typed. IMAP can be picked, and isn't said to be published; another
/// address takes nothing of the first's.
#[test]
fn an_exchange_server_found_is_proposed_with_its_page() {
    const PROPOSED: &str = "An Exchange server answers for this domain";
    let (mut a, dir, ctx, handed) = started("page-exchange-found");
    a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", false));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(!form(&mut a).ews && searches(&handed).is_empty(), "nothing known yet");
    let exchange = quatrelle_engine::model::AccountConfig {
        ews: Some(quatrelle_engine::model::EWS_AUTODISCOVER.into()),
        ..quatrelle_engine::model::AccountConfig::guess("ana@example.org")
    };
    let source = "the Exchange server of example.org".to_string();
    a.session.apply(MailEvent::Discovered { email: "ana@example.org".into(), config: Some(Box::new(exchange)), source, unverified: false });
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert!(form(&mut a).ews);
    assert_eq!(searches(&handed).len(), 1, "its page is looked for");
    let seen = texts(&ctx, &mut a);
    assert!(seen.contains(PROPOSED) && seen.contains("Exchange server (EWS)") && !seen.contains("(IMAP 993)"), "{seen}");
    told_of(&ctx, &mut a, &handed, Some(PAGE), false);
    press(&ctx, &mut a, GO);
    let asked = checks(&handed);
    let [(account, false)] = asked.as_slice() else { panic!("one check, without a password: {}", asked.len()) };
    assert_eq!((account.ews.as_deref(), account.oidc()), (Some(quatrelle_engine::model::EWS_AUTODISCOVER), Some((PAGE, "quatrelle"))));

    // IMAP all the same.
    a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", true));
    form(&mut a).advanced = true;
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    press(&ctx, &mut a, "IMAP and SMTP");
    let seen = texts(&ctx, &mut a);
    assert!(!form(&mut a).ews && seen.contains("No published settings") && !seen.contains("Settings found"), "{seen}");

    // Another address: found for the first alone.
    a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", true));
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert!(form(&mut a).ews);
    press(&ctx, &mut a, "ana@example.org");
    frame_sized(&ctx, &mut a, vec![Event::Text("x".into())], SIZE);
    assert!(!form(&mut a).ews && form(&mut a).email != "ana@example.org", "{}", form(&mut a).email);
    // One picked by hand stays, whatever is typed and found: IMAP, then the address as it was.
    press(&ctx, &mut a, "Exchange server (EWS)");
    press(&ctx, &mut a, "IMAP and SMTP");
    form(&mut a).email = "ana@example.org".into();
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert!(!form(&mut a).ews && form(&mut a).kind_picked);

    // An answer that comes while Connect's check is under way changes nothing under it.
    a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", true));
    let mut asked = Vec::new();
    let params = form(&mut a).params();
    let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_mut() else { panic!("the window") };
    f.check.ask(&a.session, params, &mut asked);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert!(!form(&mut a).ews, "changed under the check");
    form(&mut a).check.refused();
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert!(form(&mut a).ews, "once it's over");
    let _ = std::fs::remove_dir_all(dir);
}

/// In a low window, the page found while its server is being chosen, further down, comes into sight.
#[test]
fn a_page_found_comes_into_sight() {
    let low = egui::vec2(900.0, 480.0);
    let (mut a, dir, ctx, handed) = started("page-in-sight");
    a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", true));
    (form(&mut a).advanced, form(&mut a).ews) = (true, true);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], low);
    }
    // Down to the end of the window.
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(egui::pos2(low.x / 2.0, low.y / 2.0))], low);
    for _ in 0..30 {
        let down = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -300.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: Modifiers::NONE,
        };
        frame_sized(&ctx, &mut a, vec![down], low);
    }
    assert!(settled_text_at(&ctx, &mut a, "Email address", low).is_none(), "the window isn't low enough for this test");
    let (find, email) = searches(&handed).pop().expect("a search");
    a.session.apply(MailEvent::SignInPageFound { find, email, issuer: Some(PAGE.into()), password: false });
    for _ in 0..60 {
        frame_sized(&ctx, &mut a, vec![], low);
    }
    let at = settled_text_at(&ctx, &mut a, GO, low);
    assert!(at.is_some_and(|at| (0.0..low.y).contains(&at.y)), "out of sight: {at:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A domain Microsoft 365 hosts is proposed through Graph as before, and no page is
/// looked for, an Exchange server chosen by hand or not; nor is one for another kind of server,
/// or an account whose logon security was chosen (this computer's session, Kerberos, NTLM).
#[test]
fn microsoft_365_and_other_servers_look_for_no_page() {
    let (mut a, dir, ctx, handed) = started("page-m365");
    let mut c = quatrelle_engine::model::AccountConfig::guess("ana@example.org");
    c.graph = Some(quatrelle_engine::model::GRAPH_URL.into());
    a.session.apply(MailEvent::Discovered {
        email: "ana@example.org".into(),
        config: Some(Box::new(c)),
        source: "Microsoft 365".into(),
        unverified: false,
    });
    a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", true));
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert!(form(&mut a).graph, "proposed through Graph");
    adding(&ctx, &mut a, "ana@example.org");
    a.ui.dialog = Some(Dialog::add_account_with("bob@example.org", true));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(searches(&handed).is_empty(), "{:?}", searches(&handed));
    for (session, security) in [(true, LogonSecurity::Kerberos), (false, LogonSecurity::Kerberos), (false, LogonSecurity::Ntlm)] {
        let mut d = Dialog::add_account_with("cleo@example.org", true);
        if let Dialog::AddAccount(f) = &mut d {
            (f.ews, f.kerberos.session, f.kerberos.security) = (true, session, security);
        }
        a.ui.dialog = Some(d);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        assert!(searches(&handed).is_empty(), "{session} {security:?}: {:?}", searches(&handed));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The window is as wide in every state, in English and in German's long words: what is said of
/// the page goes on under itself.
#[test]
fn the_window_stays_as_wide_whatever_is_said_of_the_page() {
    for lang in ["en", "de", "fr"] {
        let (mut a, dir) = app(&format!("page-width-{lang}"));
        a.ui.language = lang.into();
        let ctx = egui::Context::default();
        for state in STATES {
            shown(&mut a, state, &mut |a| frame_sized(&ctx, a, vec![], SIZE));
            for _ in 0..4 {
                frame_sized(&ctx, &mut a, vec![], SIZE);
            }
            let id = egui::Id::unique(("dialog", std::mem::discriminant(a.ui.dialog.as_ref().unwrap())));
            let width = ctx.memory(|m| m.area_rect(id)).expect("the window").width();
            assert!(width < 560.0, "{state} in {lang}: {width}");
        }
        a.ui.dialog = None;
        let _ = std::fs::remove_dir_all(dir);
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// The keyboard alone: Tab reaches the page's button, which Space presses; and a screen
/// reader hears what each of its controls is.
#[test]
fn the_page_is_reached_by_the_keyboard_and_named() {
    let (mut a, dir, ctx, handed) = started("page-keyboard");
    adding(&ctx, &mut a, "ana@example.org");
    answered(&ctx, &mut a, &handed, Some(PAGE));
    let mut at = None;
    for _ in 0..40 {
        let t = told(&ctx, &mut a, key(Key::Tab));
        let t = if t.nodes.is_empty() { told(&ctx, &mut a, vec![]) } else { t };
        let focused = t.nodes.iter().find(|(id, _)| *id == t.focus).map(|(_, n)| (n.role(), n.label().unwrap_or_default().to_string()));
        if focused.as_ref().is_some_and(|(_, l)| l == GO) {
            at = focused;
            for name in [GO, BY_PASSWORD] {
                assert!(t.nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some(name)), "{name}");
            }
            let field = t.nodes.iter().any(|(_, n)| n.role() == Role::TextInput && n.label() == Some("Application (client) ID"));
            assert!(field, "the client ID's field");
            let read =
                |n: &egui::accesskit::Node| n.live() == Some(Live::Polite) && n.value().or(n.label()).is_some_and(|v| v.contains("auth.example.org"));
            assert!(t.nodes.iter().any(|(_, n)| read(n)), "the page is read as it shows");
            break;
        }
    }
    assert_eq!(at, Some((Role::Button, GO.to_string())), "never reached");
    assert!(checks(&handed).is_empty());
    frame_sized(&ctx, &mut a, key(Key::Space), SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(checks(&handed).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// A frame, and what a screen reader is told of it.
fn told(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> egui::accesskit::TreeUpdate {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    out.platform_output.accesskit_update.expect("AccessKit is on")
}

/// An account's settings, opened.
fn settings(ctx: &egui::Context, a: &mut MailApp, id: &str) {
    a.ui.dialog = Some(Dialog::edit_account(&a.session.account(id).unwrap().config.clone()));
    for _ in 0..4 {
        frame_sized(ctx, a, vec![], SIZE);
    }
}

fn edited(a: &MailApp) -> (bool, String, String) {
    match &a.ui.dialog {
        Some(Dialog::EditAccount(f)) => (f.oidc, f.oidc_issuer.clone(), f.oidc_client_id.clone()),
        _ => panic!("the settings are closed"),
    }
}

/// An account with a password: its settings look for nothing until the box is ticked;
/// then both fields are filled in when they're empty, the host said, and Save opens the browser.
#[test]
fn an_accounts_settings_look_for_the_page_once_ticked() {
    const BOX: &str = "Sign in on your organisation's own page (OpenID Connect)";
    let (mut a, dir, ctx, handed) = started("page-settings");
    let add = json!({"email": "ana@example.org", "ews": "mail.example.org", "password": "pw"});
    let id = a.session.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    settings(&ctx, &mut a, &id);
    assert!(searches(&handed).is_empty(), "looked for unasked");
    press(&ctx, &mut a, BOX);
    assert_eq!(searches(&handed).len(), 1);
    assert!(texts(&ctx, &mut a).contains(LOOKING));
    answered(&ctx, &mut a, &handed, Some("https://login.example.net/realms/exemple"));
    assert_eq!(edited(&a), (true, "https://login.example.net/realms/exemple".into(), "quatrelle".into()));
    let seen = texts(&ctx, &mut a);
    assert!(seen.contains("You are going to sign in on login.example.net") && seen.contains("This page isn't on example.org"), "{seen}");
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, key(Key::Enter), SIZE);
    }
    assert!(checks(&handed).is_empty() && a.session.account(&id).unwrap().config.oauth.is_none(), "nothing changes on its own, nor by Enter");
    press(&ctx, &mut a, "Save");
    assert_eq!(
        checks(&handed).last().and_then(|(c, _)| c.oidc().map(|(i, _)| i.to_string())).as_deref(),
        Some("https://login.example.net/realms/exemple")
    );
    assert!(texts(&ctx, &mut a).contains("Finish signing in in your browser, on login.example.net."));
    press(&ctx, &mut a, "Cancel");
    assert!(handed.borrow().iter().any(|j| matches!(j, Job::StopCheck { .. })) && edited(&a).0, "back to the field");
    // Fields already filled in stay as they are.
    settings(&ctx, &mut a, &id);
    if let Some(Dialog::EditAccount(f)) = a.ui.dialog.as_mut() {
        f.oidc_client_id = "typed-id".into();
    }
    press(&ctx, &mut a, BOX);
    answered(&ctx, &mut a, &handed, Some(PAGE));
    assert_eq!(edited(&a), (true, PAGE.into(), "typed-id".into()));
    // Nothing found: the two fields, empty, and no word of it.
    settings(&ctx, &mut a, &id);
    press(&ctx, &mut a, BOX);
    answered(&ctx, &mut a, &handed, None);
    assert_eq!(edited(&a), (true, String::new(), String::new()));
    let seen = texts(&ctx, &mut a);
    assert!(!seen.contains(LOOKING) && seen.contains("Sign-in page address"), "{seen}");
    let _ = std::fs::remove_dir_all(dir);
}

/// An account that signs in on a page: its settings look for nothing, unticked and
/// ticked again included, and keep its issuer whatever was found for its address.
#[test]
fn an_account_on_a_page_keeps_it() {
    const BOX: &str = "Sign in on your organisation's own page (OpenID Connect)";
    let (mut a, dir, ctx, handed) = started("page-kept");
    let add = json!({"email": "ana@example.org", "ews": "mail.example.org", "oidcIssuer": PAGE, "oidcClientId": "mail-app"});
    let id = a.session.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    let find = a.session.find_sign_in_page("ana@example.org");
    a.session.apply(MailEvent::SignInPageFound {
        find,
        email: "ana@example.org".into(),
        issuer: Some("https://login.example.net/realms/other".into()),
        password: true,
    });
    frame_sized(&ctx, &mut a, vec![], SIZE);
    handed.borrow_mut().clear();
    settings(&ctx, &mut a, &id);
    press(&ctx, &mut a, BOX);
    press(&ctx, &mut a, BOX);
    assert_eq!(edited(&a), (true, PAGE.into(), "mail-app".into()));
    assert!(searches(&handed).is_empty(), "{:?}", searches(&handed));
    assert!(!texts(&ctx, &mut a).contains("login.example.net"), "the other page is spoken of");
    let _ = std::fs::remove_dir_all(dir);
}

/// The windows' states, by the name each is saved under: looked for, found, found off the
/// address's domain (one made to look like it too), nothing found, waited for in the browser, and
/// an account's settings once the box is ticked, then once Save waits.
const STATES: [&str; 8] = ["searching", "found", "other-domain", "look-alike", "nothing", "waiting", "settings", "settings-waiting"];

/// The window in `state`, drawn by `draw` as it comes to it.
fn shown(a: &mut MailApp, state: &str, draw: &mut dyn FnMut(&mut MailApp)) {
    const EMAIL: &str = "ana@example.org";
    let issuer = match state {
        "other-domain" | "settings" | "settings-waiting" => Some("https://login.example.net/realms/exemple"),
        "look-alike" => Some("https://auth.example.org.example.net/realms/exemple"),
        "nothing" => None,
        _ => Some(PAGE),
    };
    let settings = state.starts_with("settings");
    a.ui.dialog = Some(if settings {
        let mut config = quatrelle_engine::model::AccountConfig::guess(EMAIL);
        (config.id, config.name, config.ews) = ("page".into(), "Ana".into(), Some("https://mail.example.org/EWS/Exchange.asmx".into()));
        Dialog::edit_account(&config)
    } else {
        Dialog::add_account_with(EMAIL, true)
    });
    match a.ui.dialog.as_mut() {
        Some(Dialog::AddAccount(f)) => (f.ews, f.name) = (true, "Ana".into()),
        Some(Dialog::EditAccount(f)) => {
            f.oidc = true;
            f.page.tick(EMAIL);
        }
        _ => {}
    }
    draw(a);
    draw(a);
    let find = a.session.find_sign_in_page(EMAIL);
    if state != "searching" {
        a.session.apply(MailEvent::SignInPageFound { find, email: EMAIL.into(), issuer: issuer.map(str::to_string), password: true });
    }
    draw(a);
    if state.contains("waiting") {
        let mut asked = Vec::new();
        match a.ui.dialog.as_mut() {
            Some(Dialog::AddAccount(f)) => {
                (f.oidc, f.oidc_issuer) = (true, PAGE.into());
                f.check.ask(&a.session, f.params(), &mut asked);
            }
            // (Not an account of the mailbox: its check is begun by hand.)
            Some(Dialog::EditAccount(f)) => {
                f.check.ask(&a.session, f.params(), &mut Vec::new());
                a.session.check_settings(quatrelle_engine::model::AccountConfig::guess(EMAIL), None, None);
            }
            _ => {}
        }
        for act in asked {
            a.act(act);
        }
    }
    draw(a);
    draw(a);
}

/// Every state drawn for the tour (light and dark, the pseudo-language, a screen reader's ear).
pub(crate) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    for state in STATES {
        shown(a, state, &mut |a| frame(ctx, a, vec![]));
    }
    a.ui.dialog = None;
    a.session.stop_finding_sign_in_page();
    a.session.forget_account_check();
    a.session.take_jobs();
}

/// The windows saved in each state for someone to look at (`QUATRELLE_CARDS=folder`, `QUATRELLE_CARDS_IN=fr`).
#[test]
#[ignore = "writes pictures to look at"]
fn save_the_pages_windows_to_look_at() {
    let Some(to) = std::env::var_os("QUATRELLE_CARDS").map(std::path::PathBuf::from) else { return };
    let lang = std::env::var("QUATRELLE_CARDS_IN").unwrap_or_else(|_| "fr".into());
    let size = egui::vec2(1100.0, 900.0);
    for dark in [false, true] {
        for state in STATES {
            let (mut a, dir) = app(&format!("page-look-{state}-{dark}"));
            a.ui.language.clone_from(&lang);
            a.ui.dark = Some(dark);
            let ctx = egui::Context::default();
            // The system's, given by hand (`QUATRELLE_CARDS_FONTS=regular.ttf:bold.ttf`): else words in bold aren't drawn.
            if let Some((regular, bold)) = std::env::var("QUATRELLE_CARDS_FONTS").ok().as_deref().and_then(|f| f.split_once(':')) {
                a.install_fonts(&ctx, std::fs::read(regular).ok(), std::fs::read(bold).ok());
            }
            let mut screen = Screen::new(size, 1.5);
            shown(&mut a, state, &mut |a| drop(screen.frame(&ctx, |ui| a.ui(ui))));
            for _ in 0..12 {
                screen.frame(&ctx, |ui| a.ui(ui));
            }
            let out = screen.frame(&ctx, |ui| a.ui(ui));
            let picture = screen.pixels(&ctx, out, egui::Rect::from_min_size(egui::Pos2::ZERO, size));
            let file = format!("{state}-{}.png", if dark { "dark" } else { "light" });
            picture.save_with_format(to.join(file), image::ImageFormat::Png).unwrap();
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
