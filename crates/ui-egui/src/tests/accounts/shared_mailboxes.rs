// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an Exchange or Microsoft 365 account's shared mailboxes in File › Info › Account
//! settings.

use quatrelle_engine::model::job::SharedRefusal;

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1600.0);

/// The texts a frame of Info draws, each with its colour.
fn drawn_coloured(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Color32)> {
    frame_shapes(ctx, a, vec![], SIZE)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.job.sections.first().map_or(t.fallback_color, |p| p.format.color))),
            _ => None,
        })
        .collect()
}

/// A shared mailbox the account couldn't open is said in Account settings, under its address,
/// with why: it was only in the log, and the mailbox just never came. The reason is Quatrelle's,
/// in the warning's colour, translated (never the server's English); one opened since isn't
/// said, and each one added has its row, closed from there (one that never opened has no folder
/// to close it from). Microsoft's sign-in to approve offers the sign-in on its row.
#[test]
fn a_shared_mailbox_that_cant_be_opened_is_said_in_account_settings() {
    let (mut a, _) = app("shared-mailbox-refused");
    let id = a
        .session
        .run("account.add", &json!({"email": "riley@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    for address in ["sales@contoso.example", "help@contoso.example", "boss@contoso.example"] {
        a.session.run("account.openMailbox", &json!({"account": id, "email": address, "calendar": false})).unwrap();
    }
    a.session.take_jobs();
    let ctx = egui::Context::default();
    crate::tests::open_at(&mut a, crate::backstage::Page::Info, "account");
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.clone());
    }
    for _ in 0..2 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let texts = drawn_coloured(&ctx, &mut a);
    assert!(texts.iter().any(|(t, _)| t == "Shared mailboxes"), "{texts:?}");
    for address in ["sales@contoso.example", "help@contoso.example", "boss@contoso.example"] {
        assert!(texts.iter().any(|(t, _)| t == address), "each one added has its row: {texts:?}");
    }
    assert!(!texts.iter().any(|(t, _)| t.starts_with("Couldn't be opened")), "nothing refused yet: {texts:?}");
    assert_eq!(texts.iter().filter(|(t, _)| t == "Close this mailbox").count(), 3, "{texts:?}");

    let refused =
        vec![("sales@contoso.example".to_string(), SharedRefusal::NoAccess), ("help@contoso.example".to_string(), SharedRefusal::ToApprove)];
    a.session.apply(MailEvent::SharedRefused { account: id.clone(), refused });
    let texts = drawn_coloured(&ctx, &mut a);
    let no_access = "Couldn't be opened: this account has no Full Access to it; whoever manages the mailbox can grant it";
    let warn = texts.iter().find(|(t, _)| t == no_access).map(|(_, c)| *c);
    assert!(
        warn == Some(crate::theme::Tokens::light().warn) || warn == Some(crate::theme::Tokens::dark().warn),
        "said in the warning's colour: {texts:?}"
    );
    assert!(texts.iter().any(|(t, _)| t.starts_with("Couldn't be opened: Microsoft's sign-in hasn't yet allowed")), "{texts:?}");
    assert_eq!(texts.iter().filter(|(t, _)| t.starts_with("Couldn't be opened")).count(), 2, "boss opened: {texts:?}");
    assert_eq!(texts.iter().filter(|(t, _)| t == "Sign in again…" || t == "Password…").count(), 2, "the account's, and help's: {texts:?}");

    // In French, Quatrelle's own reason too.
    a.ui.language = "fr".into();
    crate::i18n::set_current(crate::i18n::Lang::from_code("fr").unwrap());
    let texts = drawn_coloured(&ctx, &mut a);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    a.ui.language = "en".into();
    assert!(texts.iter().any(|(t, _)| t.starts_with("N'a pas pu être ouverte : ce compte n'y a pas d'accès complet")), "{texts:?}");

    // Opened at the next listing: no longer said. Closed: its row goes.
    a.session.apply(MailEvent::SharedRefused { account: id.clone(), refused: Vec::new() });
    let texts = drawn_coloured(&ctx, &mut a);
    assert!(!texts.iter().any(|(t, _)| t.starts_with("Couldn't be opened")), "{texts:?}");
    a.run("account.closeMailbox", json!({"account": id, "email": "sales@contoso.example"}));
    let texts = drawn_coloured(&ctx, &mut a);
    assert!(!texts.iter().any(|(t, _)| t == "sales@contoso.example"), "{texts:?}");
}

/// Delete in a shared mailbox that has no Deleted Items (its Inbox alone listed) asks first, as
/// for good, as Outlook does; in one that has its own, the mail goes there at once. It went on
/// without a word, and was refused (the account's Deleted Items aren't that mailbox's).
#[test]
fn delete_in_a_shared_mailbox_without_deleted_items_asks_first() {
    use quatrelle_engine::model::{Folder, FolderRole, MessageKey, Summary};
    let (mut a, _) = app("shared-mailbox-delete");
    let added = a
        .session
        .run("account.add", &json!({"email": "riley@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}));
    let id = added.unwrap()["account"].as_str().unwrap().to_string();
    for who in ["support@contoso.example", "help@contoso.example"] {
        a.session.run("account.openMailbox", &json!({"account": id, "email": who, "calendar": false})).unwrap();
    }
    let f = |path: &str, mailbox: Option<&str>, role: FolderRole| Folder {
        account: id.clone(),
        path: path.into(),
        delimiter: Some('/'),
        selectable: true,
        role: if mailbox.is_none() { role } else { FolderRole::Other },
        mailbox: mailbox.map(str::to_string),
        mailbox_role: if mailbox.is_some() { role } else { FolderRole::Other },
        ..Default::default()
    };
    let (support, help) = (Some("support@contoso.example"), Some("help@contoso.example"));
    let folders = vec![
        f("INBOX", None, FolderRole::Inbox),
        f("Deleted Items", None, FolderRole::Trash),
        f("Support", support, FolderRole::Other),
        f("Support/Inbox", support, FolderRole::Inbox),
        f("Help", help, FolderRole::Other),
        f("Help/Inbox", help, FolderRole::Inbox),
        f("Help/Deleted Items", help, FolderRole::Trash),
    ];
    a.session.apply(MailEvent::Folders { account: id.clone(), folders });
    for folder in ["Support/Inbox", "Help/Inbox"] {
        let key = MessageKey { account: id.clone(), folder: folder.into(), validity: 9, uid: 1 };
        let messages = vec![Summary { key, subject: format!("In {folder}"), date: NOW - 60, ..Default::default() }];
        let st = quatrelle_engine::store::FolderState { validity: 9, uid_next: 2, highest_modseq: 0, messages, window: 0 };
        a.session.store.as_ref().unwrap().save_folder(&id, folder, &st).unwrap();
    }
    a.session.take_jobs();
    let delete_in = |a: &mut MailApp, folder: &str| {
        a.run("folder.open", json!({"account": id, "folder": folder}));
        let key = a.session.list.first().map(|m| m.key.to_id()).unwrap();
        a.run("list.select", json!({"key": key}));
        a.ui.dialog = None;
        a.session.take_jobs();
        a.delete_mail(false);
    };
    delete_in(&mut a, "Help/Inbox");
    assert!(a.ui.dialog.is_none(), "to Help's Deleted Items at once: {:?}", a.ui.dialog.as_ref().map(std::mem::discriminant));
    delete_in(&mut a, "Support/Inbox");
    assert!(matches!(a.ui.dialog, Some(Dialog::ConfirmDelete { count: 1, exchange: true })), "asked first, as for good");
    assert!(!a.session.take_jobs().iter().any(|j| matches!(j, quatrelle_engine::model::Job::Apply { .. })), "nothing done before the answer");
}
