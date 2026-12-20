// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an account's settings checked in its window before it's added (Connect) or its
//! changed servers are saved (Save): what failed said under its field, Add anyway only where what
//! failed may not be the settings, and never a way past a refused certificate.

use super::*;
use quatrelle_engine::model::{Checked, CheckedAt};

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// Whether some text drawn now says `part`.
fn drawn(ctx: &egui::Context, a: &mut MailApp, part: &str) -> bool {
    frame_shapes(ctx, a, vec![], SIZE).iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text().contains(part)))
}

/// Press the dialog's button named `name`.
fn press(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    let Some(at) = settled_text_at(ctx, a, name, SIZE) else { panic!("no {name} button") };
    click_at(ctx, a, at, 1, SIZE);
}

/// The answer to the check running now.
fn answer(a: &mut MailApp, incoming: Checked, outgoing: Checked) {
    let Some(check) = a.session.account_check().map(|c| c.check) else { panic!("nothing checked") };
    a.session.apply(MailEvent::AccountChecked { check, incoming, outgoing });
}

fn failed(at: CheckedAt, error: &str) -> Checked {
    Checked::Failed { error: error.into(), at }
}

fn add_form(a: &mut MailApp, email: &str) {
    a.ui.dialog = Some(Dialog::add_account_with(email, true));
    if let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_mut() {
        f.name = "Zoe Park".into();
        f.password = "pw".into();
    }
}

fn added(a: &MailApp, email: &str) -> bool {
    a.session.accounts.iter().any(|x| x.config.email == email)
}

/// Connect checks first, the window open meanwhile; a server that didn't answer is said under
/// its row with Add anyway, offered only while the form still says what was checked, and which
/// adds the account as it was checked.
#[test]
fn connect_checks_the_settings_first_and_a_server_that_didnt_answer_may_be_added_anyway() {
    let (mut a, dir) = app("check-connect");
    let ctx = egui::Context::default();
    add_form(&mut a, "zoe@example.org");
    frame(&ctx, &mut a, vec![]);
    press(&ctx, &mut a, "Connect");
    assert!(matches!(a.ui.dialog, Some(Dialog::AddAccount(_))), "the window stays open for the answer");
    assert!(a.session.account_check().is_some_and(|c| !c.done()) && !added(&a, "zoe@example.org"));
    assert!(drawn(&ctx, &mut a, "Checking the settings…"));

    answer(&mut a, failed(CheckedAt::Port, "imap.example.org didn't answer within 30 seconds"), Checked::Ok);
    assert!(drawn(&ctx, &mut a, "imap.example.org didn't answer within 30 seconds"));
    assert!(drawn(&ctx, &mut a, "Add anyway") && drawn(&ctx, &mut a, "go on anyway"));
    assert!(!added(&a, "zoe@example.org"));
    // A field changed: Add anyway would add what was checked, not what's typed now.
    let port = |a: &mut MailApp, p: Option<&str>| match a.ui.dialog.as_mut() {
        Some(Dialog::AddAccount(f)) => {
            let was = f.imap_port.clone();
            if let Some(p) = p {
                f.imap_port = p.into();
            }
            was
        }
        _ => String::new(),
    };
    let was = port(&mut a, Some("143"));
    assert!(!drawn(&ctx, &mut a, "Add anyway"));
    port(&mut a, Some(&was));
    press(&ctx, &mut a, "Add anyway");
    assert!(added(&a, "zoe@example.org") && a.ui.dialog.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// A refused password, or a certificate made out to other names, is said where it's fixed and
/// never gone past: no Add anyway, no way to trust the certificate from here. Fixed and checked
/// again, the account is added once it passes.
#[test]
fn a_refused_password_or_certificate_is_never_gone_past() {
    let (mut a, dir) = app("check-refused");
    let ctx = egui::Context::default();
    add_form(&mut a, "ana@example.org");
    frame(&ctx, &mut a, vec![]);
    press(&ctx, &mut a, "Connect");
    answer(&mut a, failed(CheckedAt::Password, "sign-in failed: [AUTHENTICATIONFAILED] wrong password"), Checked::Ok);
    assert!(drawn(&ctx, &mut a, "wrong password"));
    assert!(!drawn(&ctx, &mut a, "Add anyway") && !added(&a, "ana@example.org"));

    press(&ctx, &mut a, "Connect");
    let names = "secure connection: The certificate smtp.example.org shows is for mail.corp.test, not for smtp.example.org";
    answer(&mut a, Checked::Ok, failed(CheckedAt::Certificate, names));
    assert!(drawn(&ctx, &mut a, "Certificate to check") && drawn(&ctx, &mut a, "mail.corp.test"));
    assert!(!drawn(&ctx, &mut a, "Add anyway") && !drawn(&ctx, &mut a, "Trust this certificate"), "no way past it");
    assert!(!added(&a, "ana@example.org"));

    press(&ctx, &mut a, "Connect");
    answer(&mut a, Checked::Ok, Checked::Ok);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert!(added(&a, "ana@example.org") && a.ui.dialog.is_none(), "added once it passed");
    let _ = std::fs::remove_dir_all(dir);
}

/// Save checks the servers when they or how they're signed in to changed, and saves once it
/// passes; a name changed alone is saved as it is.
#[test]
fn save_checks_changed_servers_before_they_are_saved() {
    let (mut a, dir) = app("check-save");
    let ctx = egui::Context::default();
    let params = json!({"email": "zoe@example.org", "password": "pw", "imapHost": "imap.example.org", "smtpHost": "smtp.example.org"});
    let id = a.session.run("account.add", &params).unwrap()["account"].as_str().unwrap().to_string();
    let config = |a: &MailApp| a.session.account(&id).map(|x| x.config.clone()).unwrap();
    let edit = |a: &mut MailApp, change: &dyn Fn(&mut crate::dialogs::EditForm)| {
        let Dialog::EditAccount(mut f) = Dialog::edit_account(&a.session.account(&id).unwrap().config) else { panic!("its settings") };
        change(&mut f);
        a.ui.dialog = Some(Dialog::EditAccount(f));
    };
    edit(&mut a, &|f| f.name = "Zoe P.".into());
    let before = a.session.account_check().map(|c| c.check);
    press(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none() && config(&a).name == "Zoe P.", "saved as it was");
    assert_eq!(a.session.account_check().map(|c| c.check), before, "nothing to check");

    edit(&mut a, &|f| f.imap_host = "mail.example.org".into());
    press(&ctx, &mut a, "Save");
    assert!(matches!(a.ui.dialog, Some(Dialog::EditAccount(_))) && a.session.account_check().is_some_and(|c| !c.done()));
    assert_eq!(config(&a).imap.host, "imap.example.org", "not saved yet");
    answer(&mut a, failed(CheckedAt::Password, "sign-in failed: no"), Checked::Ok);
    assert!(drawn(&ctx, &mut a, "sign-in failed: no") && !drawn(&ctx, &mut a, "Save anyway"));
    press(&ctx, &mut a, "Save");
    answer(&mut a, Checked::Ok, Checked::Ok);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none() && config(&a).imap.host == "mail.example.org", "saved once it passed");
    let _ = std::fs::remove_dir_all(dir);
}

/// An account's commands, Add, Check and Save (`account.update`), are given the password typed:
/// their params are wiped once read, whether the command took them, refused them, or never ran
/// (the domain typed with Save refused).
#[test]
fn an_accounts_params_are_wiped_once_read() {
    use crate::tests::wiped::was;
    let (mut a, dir) = app("account-params-wiped");
    let submit = |a: &mut MailApp, id: &'static str, p: serde_json::Value| a.act(crate::Action::Submit(id, p));
    submit(&mut a, "account.check", json!({"email": "zoe@example.org", "password": "check-secret"}));
    assert!(was("check-secret"), "account.check's");
    submit(&mut a, "account.add", json!({"email": "zoe@example.org", "password": "add-secret"}));
    assert!(was("add-secret"), "account.add's");
    let Some(id) = a.session.accounts.iter().find(|x| x.config.email == "zoe@example.org").map(|x| x.config.id.clone()) else { panic!("added") };
    submit(&mut a, "account.update", json!({"account": id, "email": "zoe@example.org", "password": "update-secret"}));
    assert!(was("update-secret"), "account.update's");
    submit(&mut a, "account.add", json!({"email": "", "password": "refused-secret"}));
    assert!(a.session.notices.iter().any(|n| n.error), "refused");
    assert!(was("refused-secret"), "a refused command's");
    a.act(crate::Action::SaveWithDomain(json!({"account": "nobody", "domain": "example.net"}), json!({"account": id, "password": "domain-secret"})));
    assert!(was("domain-secret"), "Save's, its domain refused");
    let _ = std::fs::remove_dir_all(dir);
}

/// What a check was asked with (the password typed) is wiped once let go: a failed answer looked
/// at, asked again, refused, and the window closed.
#[test]
fn what_a_check_was_asked_with_is_wiped_once_let_go() {
    use crate::tests::wiped::was;
    let (mut a, dir) = app("check-wiped");
    let ctx = egui::Context::default();
    let typed = |a: &mut MailApp, password: &str| {
        if let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_mut() {
            f.password = password.into();
        }
    };
    add_form(&mut a, "zoe@example.org");
    typed(&mut a, "asked-first");
    frame(&ctx, &mut a, vec![]);
    press(&ctx, &mut a, "Connect");
    assert!(was("asked-first"), "the command's copy");
    // Typed again before the answer: what the form says now isn't what was asked.
    typed(&mut a, "typed-then");
    answer(&mut a, failed(CheckedAt::Password, "sign-in failed: no"), Checked::Ok);
    frame(&ctx, &mut a, vec![]);
    assert!(was("asked-first"), "a failed answer's copy, once looked at");
    press(&ctx, &mut a, "Connect");
    assert!(was("asked-first"), "asked again: what was asked before");
    if let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_mut() {
        f.check.refused();
    }
    assert!(was("typed-then"), "refused");
    typed(&mut a, "asked-last");
    press(&ctx, &mut a, "Connect");
    assert!(was("asked-last") && matches!(a.ui.dialog, Some(Dialog::AddAccount(_))), "asked, the window open");
    press(&ctx, &mut a, "Cancel");
    assert!(a.ui.dialog.is_none() && was("asked-last"), "the window closed");
    let _ = std::fs::remove_dir_all(dir);
}

/// The windows as their settings are checked, for the tour (light and dark, the pseudo-language):
/// Add an email account while it runs, after a server that didn't answer, a refused password and
/// a certificate made out to other names; Server settings after the outgoing server failed.
pub(crate) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let states = [
        None,
        Some((failed(CheckedAt::Port, "imap.studio.example didn't answer within 30 seconds"), Checked::Ok)),
        Some((failed(CheckedAt::Password, "sign-in failed: wrong password"), Checked::Ok)),
        Some((
            Checked::Ok,
            failed(CheckedAt::Certificate, "The certificate smtp.studio.example shows is for mail.corp.test, not for smtp.studio.example"),
        )),
    ];
    for state in states {
        add_form(a, "zoe@studio.example");
        let mut asked = Vec::new();
        if let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_mut() {
            f.check.ask(&a.session, f.params(), &mut asked);
        }
        for act in asked {
            a.act(act);
        }
        frame(ctx, a, vec![]);
        if let Some((incoming, outgoing)) = state {
            answer(a, incoming, outgoing);
            frame(ctx, a, vec![]);
        }
    }
    let mut config = quatrelle_engine::model::AccountConfig::guess("riley@studio.example");
    config.id = "checked".into();
    let mut d = Dialog::edit_account(&config);
    if let Dialog::EditAccount(f) = &mut d {
        f.imap_host = "mail.studio.example".into();
        f.check.ask(&a.session, f.params(), &mut Vec::new());
    }
    a.ui.dialog = Some(d);
    a.session.check_settings(config, None, None);
    answer(a, Checked::Ok, failed(CheckedAt::Server, "no server called smtp.studio.example could be found"));
    frame(ctx, a, vec![]);
    a.ui.dialog = None;
    a.session.forget_account_check();
    a.session.take_jobs();
}
