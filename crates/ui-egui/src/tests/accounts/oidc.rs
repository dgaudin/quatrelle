// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the organisation's own sign-in page (OpenID Connect) in the account forms — the two
//! fields shown, carried with the account, Connect waiting for the issuer to check — and an
//! agent's ask about it naming the page's host.

use super::*;
use crate::AgentAnswer;

pub(crate) mod finding;

/// The Add account form, Exchange server (EWS) kind, offers the organisation's sign-in page with
/// its two fields; the params carry them (trimmed, one trailing slash off the issuer), and the
/// form is ready to Connect on them — no password — only when the issuer checks.
#[test]
fn the_account_form_offers_the_organisations_sign_in() {
    let (mut a, dir) = app("oidc-form");
    let ctx = egui::Context::default();
    let mut d = Dialog::add_account_with("ana@example.org", true);
    if let Dialog::AddAccount(f) = &mut d {
        f.ews = true;
        f.ews_url = "mail.example.org".into();
        f.oidc = true;
        f.oidc_issuer = " https://auth.example.org/realms/mail/ ".into();
        f.oidc_client_id = " quatrelle ".into();
    }
    a.ui.dialog = Some(d);
    let mut texts = String::new();
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![]);
        texts = frame_shapes(&ctx, &mut a, vec![], egui::vec2(900.0, 1400.0))
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        if texts.contains("Sign-in page address") {
            break;
        }
    }
    assert!(texts.contains("Sign-in page address") && texts.contains("Application (client) ID"), "the two fields: {texts}");
    assert!(!texts.contains("That isn't a sign-in page address"), "a valid issuer says nothing: {texts}");
    let p = match &mut a.ui.dialog {
        Some(Dialog::AddAccount(f)) => {
            assert!(f.oidc_ready(), "both fields check");
            let p = f.params();
            f.oidc_issuer = "http://auth.example.org".into();
            assert!(!f.oidc_ready(), "an http issuer doesn't check: Connect waits");
            f.oidc_issuer = " https://auth.example.org/realms/mail/ ".into();
            p
        }
        _ => panic!("the Add account dialog"),
    };
    assert_eq!((p["oidcIssuer"].as_str(), p["oidcClientId"].as_str()), (Some("https://auth.example.org/realms/mail"), Some("quatrelle")));
    assert_eq!(p["ews"].as_str(), Some("mail.example.org"), "as typed; the engine gives it its https address");
    // Added through it: the account carries the pair, and signs in through the browser.
    a.act(crate::Action::Submit("account.add", p));
    let added = a.session.accounts.iter().find(|x| x.config.email == "ana@example.org").unwrap().config.clone();
    assert_eq!((added.oauth.as_deref(), added.oidc()), (Some("oidc"), Some(("https://auth.example.org/realms/mail", "quatrelle"))));
    // Its server settings show the page again, and change it.
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&added) else { panic!("the server settings") };
    assert!(e.oidc && e.oidc_issuer == "https://auth.example.org/realms/mail" && e.oidc_client_id == "quatrelle");
    e.oidc_issuer = "https://login.example.com/realms/other".into();
    let p = e.params();
    assert_eq!(p["oidcIssuer"].as_str(), Some("https://login.example.com/realms/other"));
    a.ui.dialog = Some(Dialog::EditAccount(e));
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Submit("account.update", p));
    assert_eq!(a.session.account(&added.id).unwrap().config.oidc(), Some(("https://login.example.com/realms/other", "quatrelle")));
    let _ = std::fs::remove_dir_all(dir);
}

/// The account settings switch a password EWS account to the organisation's page and back: the
/// unchecked page goes as two nulls (so the mode is removed, not left half-set), the params carry
/// the pair when it's checked, `sign_in_changed` sees the choice (Save then runs `account.check`,
/// the browser sign-in), and the account ends up `oidc` then password again with the kept
/// sign-in forgotten each time.
#[test]
fn the_account_settings_switch_to_and_from_oidc() {
    use quatrelle_engine::model::Job;
    const ISSUER: &str = "https://auth.example.org/realms/mail";
    let (mut a, dir) = app("oidc-switch-ui");
    let id = a.session.run("account.add", &json!({"email": "ana@example.org", "ews": "mail.example.org", "password": "pw"})).unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.take_jobs();
    let config = a.session.account(&id).unwrap().config.clone();
    assert_eq!(config.oauth, None);
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&config) else { panic!("the server settings") };
    assert!(!e.oidc && !e.sign_in_changed(), "nothing changed yet");
    // The page chosen: the pair goes with the params, and Save would check (the browser sign-in).
    e.oidc = true;
    e.oidc_issuer = format!(" {ISSUER}/ ");
    e.oidc_client_id = " quatrelle ".into();
    let p = e.params();
    assert_eq!((p["oidcIssuer"].as_str(), p["oidcClientId"].as_str()), (Some(ISSUER), Some("quatrelle")));
    assert!(e.sign_in_changed(), "the choice changed: Save runs account.check");
    a.act(crate::Action::Submit("account.update", p));
    let c = a.session.account(&id).unwrap().config.clone();
    assert_eq!((c.oauth.as_deref(), c.oidc()), (Some("oidc"), Some((ISSUER, "quatrelle"))), "switched to the page");
    let jobs = a.session.take_jobs();
    assert!(
        jobs.iter().any(|j| matches!(j, Job::ForgetSignIn { .. })) && jobs.iter().any(|j| matches!(j, Job::Start { password: None, .. })),
        "the kept password forgotten, a start with none: {jobs:?}"
    );
    // The page unchecked: two nulls, the mode goes, the account is a password one again.
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&c) else { panic!() };
    assert!(e.oidc, "shown as it is");
    e.oidc = false;
    let p = e.params();
    assert!(p["oidcIssuer"].is_null() && p["oidcClientId"].is_null(), "the unchecked page goes as nulls: {p}");
    assert!(!e.sign_in_changed(), "leaving the page is saved as it is: the Start without a password asks for it");
    a.act(crate::Action::Submit("account.update", p));
    let c = a.session.account(&id).unwrap().config.clone();
    assert_eq!((c.oauth.as_deref(), c.oidc()), (None, None), "back to the password, pair cleared");
    let jobs = a.session.take_jobs();
    assert!(
        jobs.iter().any(|j| matches!(j, Job::ForgetSignIn { .. })) && jobs.iter().any(|j| matches!(j, Job::Start { password: None, .. })),
        "{jobs:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// An agent asking to add or change an account with an issuer is told the page's host in words:
/// that is where its sign-in (and the token it gets) goes.
#[test]
fn an_agent_asking_to_set_an_issuer_names_it() {
    let (mut a, dir) = app("oidc-ask");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let AgentAnswer::Asking(t) = a.agent_request(
        "engine.execute",
        &json!({"command": "account.add", "params": {"email": "ana@example.org", "ews": "mail.example.org", "oidcIssuer": "https://auth.example.org/realms/mail", "oidcClientId": "quatrelle"}}),
    ) else {
        panic!("account.add asks")
    };
    let ask = a.ui.agents.asks.iter().find(|x| x.ticket == t).expect("the ask is waiting");
    assert!(ask.about.iter().any(|l| l == "Sign-in page: auth.example.org"), "the host in words: {:?}", ask.about);
    assert!(ask.about.iter().any(|l| l == "App (client) ID: quatrelle"), "{:?}", ask.about);
    assert!(ask.all_said, "every param said: {:?}", ask.about);
    assert!(a.agent_withdraw(t));
    let _ = std::fs::remove_dir_all(dir);
}

/// Leaving the organisation's page by unchecking it in the account's settings saves as it is:
/// the real Save button submits `account.update` (no `account.check` — the form has no password
/// field for one), the account is a password one again, and a Start with no password asks for
/// it. Changing the Exchange address (or the user name, the User-Agent) of a page account still
/// checks before saving.
#[test]
fn unchecking_the_page_saves_without_a_check_and_an_address_change_still_checks() {
    const SIZE: egui::Vec2 = egui::vec2(1280.0, 1400.0);
    let (mut a, dir) = app("oidc-uncheck-save");
    let handed: Handed = Default::default();
    a.backend = Box::new(Recorder(handed.clone()));
    let ctx = egui::Context::default();
    let id = a.session.run("account.add", &json!({"email": "ana@example.org", "ews": "mail.example.org", "password": "pw"})).unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.take_jobs();
    a.session
        .run("account.update", &json!({"account": id, "oidcIssuer": "https://auth.example.org/realms/mail", "oidcClientId": "quatrelle"}))
        .unwrap();
    a.session.take_jobs();
    let config = a.session.account(&id).unwrap().config.clone();
    assert_eq!(config.oauth.as_deref(), Some("oidc"), "on the page");
    // The settings, the page unchecked by clicking its checkbox, then the real Save button.
    let Dialog::EditAccount(e) = Dialog::edit_account(&config) else { panic!("the server settings") };
    assert!(e.oidc);
    a.ui.dialog = Some(Dialog::EditAccount(e));
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    uncheck_the_page(&ctx, &mut a, SIZE);
    assert!(matches!(&a.ui.dialog, Some(Dialog::EditAccount(f)) if !f.oidc), "the click unchecked the page");
    handed.borrow_mut().clear();
    let before = a.session.account_check().map(|c| c.check);
    press_save(&ctx, &mut a, SIZE);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.session.account_check().map(|c| c.check), before, "no check on leaving the page: Save saved");
    assert!(a.ui.dialog.is_none(), "the window closed: saved, not checked");
    let c = a.session.account(&id).unwrap().config.clone();
    assert_eq!((c.oauth.as_deref(), c.oidc()), (None, None), "back to the password, pair cleared");
    // The jobs handed out: no check, the kept sign-in forgotten, a start with no password.
    let jobs = handed.borrow().clone();
    assert!(!jobs.iter().any(|j| matches!(j, quatrelle_engine::model::Job::CheckAccount { .. })), "no check job: {jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, quatrelle_engine::model::Job::ForgetSignIn { .. })), "{jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, quatrelle_engine::model::Job::Start { password: None, .. })), "a start with no password: {jobs:?}");
    // (The ForgetSignIn + Start-without-password jobs of the switch are asserted at the engine
    // level, in an_ews_account_switches_from_password_to_oidc_and_back: the app drains the jobs
    // between frames here.)
    // The Exchange address changed on a page account: Save checks before saving.
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&c) else { panic!() };
    assert!(!e.oidc, "a password account now");
    e.oidc = true;
    e.oidc_issuer = "https://auth.example.org/realms/mail".into();
    e.oidc_client_id = "quatrelle".into();
    assert!(e.sign_in_changed(), "entering the page is still a sign-in change: Save checks");
    // Now on the page: only the Exchange address changes, Save checks again (the EWS probe runs).
    a.session
        .run("account.update", &json!({"account": id, "oidcIssuer": "https://auth.example.org/realms/mail", "oidcClientId": "quatrelle"}))
        .unwrap();
    a.session.take_jobs();
    let c = a.session.account(&id).unwrap().config.clone();
    assert_eq!(c.oauth.as_deref(), Some("oidc"));
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&c) else { panic!() };
    assert!(e.oidc && !e.sign_in_changed());
    e.ews = Some("other.example.org".into());
    assert!(e.sign_in_changed(), "the Exchange address changed on a page account");
    a.ui.dialog = Some(Dialog::EditAccount(e));
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    let before = a.session.account_check().map(|c| c.check);
    press_save(&ctx, &mut a, SIZE);
    frame(&ctx, &mut a, vec![]);
    assert_ne!(a.session.account_check().map(|c| c.check), before, "Save checked the new address");
    assert!(a.session.account_check().is_some_and(|c| !c.done()), "a check is running");
    let _ = std::fs::remove_dir_all(dir);
}

/// The jobs handed to the backend from now on.
type Handed = std::rc::Rc<std::cell::RefCell<Vec<quatrelle_engine::model::Job>>>;

struct Recorder(Handed);

impl crate::Backend for Recorder {
    fn submit(&mut self, job: quatrelle_engine::model::Job) {
        self.0.borrow_mut().push(job);
    }

    fn poll(&mut self) -> Vec<quatrelle_engine::model::Event> {
        Vec::new()
    }
}

/// Uncheck the organisation's page by clicking its checkbox label.
fn uncheck_the_page(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) {
    let at = settled_text_at(ctx, a, "Sign in on your organisation's own page (OpenID Connect)", size).expect("the page's checkbox");
    click_at(ctx, a, at, 1, size);
}

/// Press the dialog's Save button at `size`.
fn press_save(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) {
    let at = settled_text_at(ctx, a, "Save", size).expect("the Save button");
    click_at(ctx, a, at, 1, size);
}

/// Leaving the organisation's page while changing the Exchange address in the same Save saves
/// without a check: the window closes and the account is a password one again with the new
/// address — the check would run in password mode with no password; the Start without one
/// asks for it and checks the new servers then.
#[test]
fn leaving_the_page_while_changing_the_address_still_saves() {
    const SIZE: egui::Vec2 = egui::vec2(1280.0, 1400.0);
    let (mut a, dir) = app("oidc-leave-and-change");
    let handed: Handed = Default::default();
    a.backend = Box::new(Recorder(handed.clone()));
    let ctx = egui::Context::default();
    let id = a.session.run("account.add", &json!({"email": "ana@example.org", "ews": "mail.example.org", "password": "pw"})).unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.take_jobs();
    a.session
        .run("account.update", &json!({"account": id, "oidcIssuer": "https://auth.example.org/realms/mail", "oidcClientId": "quatrelle"}))
        .unwrap();
    a.session.take_jobs();
    let config = a.session.account(&id).unwrap().config.clone();
    assert_eq!(config.oauth.as_deref(), Some("oidc"));
    // The page unchecked by clicking its checkbox, and the Exchange address, the user name and
    // the User-Agent changed in the same form, then the real Save button.
    let Dialog::EditAccount(e) = Dialog::edit_account(&config) else { panic!("the server settings") };
    assert!(e.oidc);
    a.ui.dialog = Some(Dialog::EditAccount(e));
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    uncheck_the_page(&ctx, &mut a, SIZE);
    if let Some(Dialog::EditAccount(f)) = a.ui.dialog.as_mut() {
        assert!(!f.oidc, "the click unchecked the page");
        f.ews = Some("other.example.org".into());
        f.username = "other-user".into();
        f.user_agent = "OtherAgent/1.0".into();
    }
    handed.borrow_mut().clear();
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    let before = a.session.account_check().map(|c| c.check);
    press_save(&ctx, &mut a, SIZE);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.session.account_check().map(|c| c.check), before, "no check: leaving the page saves even with other changes");
    assert!(a.ui.dialog.is_none(), "the window closed: saved, not checked");
    let c = a.session.account(&id).unwrap().config.clone();
    assert_eq!((c.oauth.as_deref(), c.oidc()), (None, None), "back to the password");
    assert!(c.ews.as_deref().is_some_and(|u| u.contains("other.example.org")), "the new address saved: {c:?}");
    assert_eq!(c.username, "other-user", "the new user name saved");
    assert_eq!(c.user_agent.as_deref(), Some("OtherAgent/1.0"), "the new User-Agent saved");
    let jobs = handed.borrow().clone();
    assert!(!jobs.iter().any(|j| matches!(j, quatrelle_engine::model::Job::CheckAccount { .. })), "no check job: {jobs:?}");
    assert!(
        jobs.iter().any(|j| matches!(j, quatrelle_engine::model::Job::Start { password: None, .. })),
        "a start with no password asks for it: {jobs:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
