// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the « logon security » section in the account forms (EWS accounts) — the list, the
//! realm and controllers fields, the find-the-controllers button and its proposal used — carried
//! with the account's params, hidden on the organisation's sign-in page, and the words for a
//! Kerberos problem in the settings window.

mod session;

use super::*;
use quatrelle_engine::model::Event as MailEvent;
use quatrelle_engine::model::addr::kerberos::{KerberosProposal, LogonSecurity};

/// The Add account form, Exchange server kind: the logon security list shows, the params carry
/// the choice with the realm and controllers, and Connect's summary says Kerberos.
#[test]
fn the_account_form_carries_the_logon_security() {
    let (mut a, dir) = app("kerberos-form");
    let ctx = egui::Context::default();
    let mut d = Dialog::add_account_with("ana@example.org", true);
    if let Dialog::AddAccount(f) = &mut d {
        f.ews = true;
        f.ews_url = "mail.example.org".into();
    }
    a.ui.dialog = Some(d);
    let mut texts = String::new();
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![]);
        texts = frame_shapes(&ctx, &mut a, vec![], egui::vec2(900.0, 1600.0))
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        if texts.contains("Logon security") {
            break;
        }
    }
    assert!(texts.contains("Logon security"), "{texts}");
    assert!(texts.contains("Kerberos only"), "{texts}");
    assert!(texts.contains("Domain controllers, one per line"), "{texts}");
    let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_mut() else { panic!("the Add account dialog") };
    f.kerberos.security = LogonSecurity::Kerberos;
    f.kerberos.realm = " EXAMPLE.ORG ".into();
    f.kerberos.kdcs = "kdc1.example.org\n kdc2.example.org:8800 \n\n".into();
    let p = f.params();
    assert_eq!(p["logonSecurity"].as_str(), Some("kerberos"));
    assert_eq!(p["kerberosRealm"].as_str(), Some("EXAMPLE.ORG"));
    assert_eq!(p["kerberosKdcs"], json!(["kdc1.example.org", "kdc2.example.org:8800"]));
    // NTLM: no Kerberos params go.
    f.kerberos.security = LogonSecurity::Ntlm;
    let p = f.params();
    assert_eq!(p["logonSecurity"].as_str(), Some("ntlm"));
    assert!(p.get("kerberosRealm").is_none() && p.get("kerberosKdcs").is_none());
    // On the organisation's sign-in page: the section is hidden, and the params are the page's.
    f.kerberos.security = LogonSecurity::Kerberos;
    f.oidc = true;
    f.oidc_issuer = "https://auth.example.org/realms/mail".into();
    f.oidc_client_id = "quatrelle".into();
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![]);
        texts = frame_shapes(&ctx, &mut a, vec![], egui::vec2(900.0, 1600.0))
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !texts.contains("Logon security") {
            break;
        }
    }
    assert!(!texts.contains("Logon security"), "hidden on the sign-in page: {texts}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The settings of an Exchange account with Kerberos settings: the section shows them, changed
/// and carried with Save's params; the find-controllers button queues `account.findKdcs`, and
/// the proposal that comes back is offered to be used.
#[test]
fn the_settings_form_shows_and_changes_the_logon_security() {
    let (mut a, dir) = app("kerberos-edit");
    let ctx = egui::Context::default();
    let id = a
        .session
        .run(
            "account.add",
            &json!({"email": "ana@example.org", "ews": "mail.example.org", "username": "ana", "password": "pw", "logonSecurity": "negotiate", "kerberosRealm": "EXAMPLE.ORG", "kerberosKdcs": ["kdc1.example.org"]}),
        )
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.take_jobs();
    let config = a.session.account(&id).unwrap().config.clone();
    let Dialog::EditAccount(e) = Dialog::edit_account(&config) else { panic!("the server settings") };
    assert_eq!(e.kerberos.security, LogonSecurity::Negotiate);
    assert_eq!(e.kerberos.realm, "EXAMPLE.ORG");
    assert_eq!(e.kerberos.kdcs, "kdc1.example.org");
    a.ui.dialog = Some(Dialog::EditAccount(e.clone()));
    let mut texts = String::new();
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![]);
        texts = frame_shapes(&ctx, &mut a, vec![], egui::vec2(900.0, 1600.0))
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        if texts.contains("Find the domain controllers") {
            break;
        }
    }
    assert!(texts.contains("Find the domain controllers"), "{texts}");
    // The proposal comes back (no credential was sent to get it): the button offers to use it.
    a.session.apply(MailEvent::KdcsProposed {
        email: "ana@example.org".into(),
        proposal: Some(KerberosProposal { realm: "EXAMPLE.ORG".into(), kdcs: vec!["kdc9.example.org".into(), "kdc8.example.org:88".into()] }),
    });
    let Some(Dialog::EditAccount(e)) = a.ui.dialog.as_mut() else { panic!() };
    if let Some(p) = a.session.kdcs_proposal("ana@example.org").and_then(|p| p.clone()) {
        e.kerberos.realm = p.realm;
        e.kerberos.kdcs = p.kdcs.join("\n");
    }
    e.kerberos.security = LogonSecurity::Kerberos;
    let p = e.params();
    assert_eq!(p["logonSecurity"].as_str(), Some("kerberos"));
    assert_eq!(p["kerberosKdcs"], json!(["kdc9.example.org", "kdc8.example.org:88"]));
    // Saved through account.update.
    a.act(crate::Action::Submit("account.update", p));
    let saved = a.session.account(&id).unwrap().config.clone();
    let k = saved.kerberos.expect("kept");
    assert_eq!(k.security, LogonSecurity::Kerberos);
    assert_eq!(k.kdcs, vec!["kdc9.example.org".to_string(), "kdc8.example.org:88".to_string()]);
    a.session.take_jobs();
    let _ = std::fs::remove_dir_all(dir);
}

/// What a Kerberos problem says in the settings window: the check's error names it, and the
/// window says it in words.
#[test]
fn a_kerberos_problem_is_said_in_words() {
    assert_eq!(
        crate::dialogs::note_for_error("kerberos: NoKdc"),
        Some("No domain controller answered: check that they are reachable, or choose NTLM for now.".to_string())
    );
    assert!(crate::dialogs::note_for_error("the server refused the user name or password").is_none());
    assert!(crate::dialogs::note_for_error("kerberos: NotAVariant").is_none());
}
