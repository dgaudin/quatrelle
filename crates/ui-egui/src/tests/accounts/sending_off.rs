// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An organisation that turned sending over SMTP off (issue #403): the window asks, once nothing
//! else is open and once while Quatrelle runs, whether to use Microsoft Graph, without Sign in
//! again; the message waiting in the Outbox says why and offers it too.

use super::*;
use quatrelle_engine::model::MICROSOFT_SMTP_CLOSED;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// Microsoft's refusal as the network side words it.
fn refused() -> String {
    format!(
        "{MICROSOFT_SMTP_CLOSED}: permanent error (535): 5.7.139 Authentication unsuccessful, SmtpClientAuthentication is disabled for the Tenant."
    )
}

/// Every text drawn once the window has settled (a first frame draws nothing).
fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..3 {
        frame_sized(ctx, a, vec![], SIZE);
    }
    frame_shapes(ctx, a, vec![], SIZE)
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// A Microsoft account signing in with Microsoft, in a copy that can.
fn microsoft_account(a: &mut MailApp) -> String {
    a.session.oauth_available = vec!["microsoft".into()];
    a.run("account.add", json!({"email": "zoe@hotmail.com", "oauth": "microsoft"}));
    a.ui.dialog = None;
    a.session.accounts.iter().find(|x| x.config.email == "zoe@hotmail.com").map(|x| x.config.id.clone()).unwrap_or_default()
}

fn moved_to_graph(a: &MailApp) -> bool {
    a.session.accounts.iter().any(|x| x.config.email == "zoe@hotmail.com" && x.config.graph.is_some())
}

/// Not sent for that reason: asked once nothing else is open, not again while Quatrelle runs;
/// Mail can't be sent, why, no Sign in again, and Use Microsoft Graph moves the account there.
#[test]
fn sending_turned_off_offers_microsoft_graph() {
    let (mut a, dir) = app("smtp-closed");
    let ctx = egui::Context::default();
    a.session.prefs.animations = false;
    let id = microsoft_account(&mut a);
    a.ui.dialog = Some(Dialog::NoAttachment);
    a.session.apply(MailEvent::SendFailed { account: id.clone(), id: 1, error: refused(), unconfirmed: false });
    a.announce(&ctx);
    assert!(matches!(a.ui.dialog, Some(Dialog::NoAttachment)), "asked over another dialog: {:?}", a.ui.dialog);
    a.ui.dialog = None;
    a.announce(&ctx);
    assert!(
        matches!(&a.ui.dialog, Some(Dialog::MailboxClosed { account, sending: true, error, .. }) if *account == id && error == MICROSOFT_SMTP_CLOSED),
        "{:?}",
        a.ui.dialog
    );
    assert!(a.session.ask_password.is_empty(), "{:?}", a.session.ask_password);
    let said = texts(&ctx, &mut a);
    assert!(said.iter().any(|t| t == "Mail can't be sent"), "{said:?}");
    assert!(said.iter().any(|t| t == MICROSOFT_SMTP_CLOSED), "{said:?}");
    assert!(!said.iter().any(|t| t.contains("Turned IMAP on")), "{said:?}");
    // Closed: not asked again while Quatrelle runs.
    a.ui.dialog = None;
    a.session.apply(MailEvent::Queued { account: id.clone(), id: 2, error: refused() });
    a.announce(&ctx);
    assert!(a.ui.dialog.is_none(), "asked again: {:?}", a.ui.dialog);
    a.ui.dialog = Some(Dialog::MailboxClosed { account: id, email: "zoe@hotmail.com".into(), error: MICROSOFT_SMTP_CLOSED.into(), sending: true });
    let at = settled_text_at(&ctx, &mut a, "Use Microsoft Graph", SIZE).expect("Use Microsoft Graph");
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert!(moved_to_graph(&a), "it goes through Microsoft Graph");
    let _ = std::fs::remove_dir_all(dir);
}

/// The message waiting in the Outbox says why, in the interface's language, and offers Microsoft
/// Graph, which asks first; an account that can't move isn't offered it.
#[test]
fn the_outbox_offers_microsoft_graph_for_mail_smtp_refused() {
    let (mut a, dir) = app("smtp-closed-outbox");
    let ctx = egui::Context::default();
    a.session.prefs.animations = false;
    a.session.prefs.new_mail_window = false;
    let id = microsoft_account(&mut a);
    let store = a.session.store.clone().unwrap();
    for (n, account) in [(7u64, id.as_str()), (8, quatrelle_engine::sample::SAMPLE_ACCOUNT)] {
        let raw = format!("From: zoe@hotmail.com\r\nTo: ann@studio.example\r\nSubject: Lunch {n}\r\n\r\nAt one?\r\n");
        let item = quatrelle_engine::store::OutboxItem {
            id: n,
            recipients: vec!["ann@studio.example".into()],
            queued: NOW + n as i64,
            attempts: 1,
            error: Some(refused()),
            ..Default::default()
        };
        store.outbox_add(account, &item, raw.as_bytes()).unwrap();
    }
    a.session.refresh_outbox();
    a.run("folder.outbox", json!({}));
    let key = |a: &MailApp, subject: &str| a.session.list.iter().find(|m| m.subject == subject).map(|m| m.key.clone()).unwrap_or_default();
    // The sample account isn't Microsoft's: nothing to offer.
    let other = key(&a, "Lunch 8");
    a.session.open_message(&other);
    let said = texts(&ctx, &mut a);
    assert!(!said.iter().any(|t| t == "Use Microsoft Graph…"), "{said:?}");
    let lunch = key(&a, "Lunch 7");
    a.session.open_message(&lunch);
    let said = texts(&ctx, &mut a);
    assert!(said.iter().any(|t| t.starts_with("Waiting in the Outbox. Last try: Microsoft won't take mail")), "{said:?}");
    let at = settled_text_at(&ctx, &mut a, "Use Microsoft Graph…", SIZE).expect("offered in the Outbox");
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert!(matches!(&a.ui.dialog, Some(Dialog::MailboxClosed { account, sending: true, .. }) if *account == id), "{:?}", a.ui.dialog);
    assert!(!moved_to_graph(&a), "moved before it was asked");
    // In French, Microsoft's words left as they came.
    a.ui.dialog = None;
    a.ui.language = "fr".into();
    crate::i18n::set_current(crate::i18n::Lang::from_code("fr").unwrap_or(crate::i18n::Lang::EN));
    let said = texts(&ctx, &mut a);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let pane = said.iter().find(|t| t.starts_with("En attente dans la boîte d’envoi")).cloned().unwrap_or_default();
    assert!(pane.contains("Microsoft n’accepte pas") && pane.contains("SMTP ; son organisation"), "{said:?}");
    let _ = std::fs::remove_dir_all(dir);
}
