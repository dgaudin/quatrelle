// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message's sensitivity, expiry, delivery receipt and copy, from the command that
//! sets them to its draft, the Outbox and the network layer; what can't be had said before it
//! goes; and a delivery report matched with what was sent, or with nothing.

use quatrelle_model::{SendOptions, Sensitivity, SentCopy};

use super::*;

/// An IMAP account (or `ews`, `gmail`) with its usual folders and one of its own.
fn account(name: &str, kind: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let a = s.accounts.iter_mut().find(|a| a.config.id == id).unwrap();
    match kind {
        "ews" => a.config.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into()),
        "gmail" => a.config.smtp.host = "smtp.gmail.com".into(),
        _ => {}
    }
    let folders: Vec<_> = [
        ("INBOX", FolderRole::Inbox),
        ("Sent", FolderRole::Sent),
        ("Drafts", FolderRole::Drafts),
        ("Trash", FolderRole::Trash),
        ("Projects", FolderRole::Other),
    ]
    .into_iter()
    .map(|(path, role)| quatrelle_model::Folder { account: id.clone(), path: path.into(), role, selectable: true, ..Default::default() })
    .collect();
    s.store.as_ref().unwrap().save_folders(&id, &folders).unwrap();
    s.apply(Event::Folders { account: id.clone(), folders });
    s.take_jobs();
    (s, id)
}

/// A message being written with everything asked for.
fn written(s: &mut Session) {
    s.run("mail.new", &json!({})).unwrap();
    s.run(
        "compose.update",
        &json!({"to": "ana@example.com", "subject": "Plans", "body": "Here", "sensitivity": "private", "expires": NOW + 7200,
            "deliveryReceipt": true, "sentCopy": {"folder": "Projects"}}),
    )
    .unwrap();
}

fn asked() -> SendOptions {
    SendOptions { delivery_receipt: true, copy: SentCopy::Folder("Projects".into()) }
}

/// The one message handed to the network layer.
fn handed(s: &mut Session) -> (Vec<u8>, Option<String>, SendOptions) {
    let sent = s
        .take_jobs()
        .into_iter()
        .find_map(|j| if let Job::Send { raw, sent_folder, options, .. } = j { Some((raw, sent_folder, options)) } else { None });
    sent.expect("handed over")
}

#[test]
fn what_is_asked_goes_beside_the_message_never_in_it() {
    let (mut s, _) = account("options-sent", "");
    written(&mut s);
    s.run("compose.send", &json!({})).unwrap();
    let (raw, folder, options) = handed(&mut s);
    assert_eq!((options, folder.as_deref()), (asked(), Some("Projects")));
    let head = String::from_utf8_lossy(&raw).split("\r\n\r\n").next().unwrap().to_string();
    assert!(head.contains("Sensitivity: Private\r\n") && head.contains("Expires: "), "{head}");
    // Where the sender keeps their copy is nobody else's to know.
    assert!(!head.contains("X-Quatrelle") && !head.contains("Projects"), "{head}");
    done(s);
}

/// Kept in Drafts, the message left and opened again: as it was asked, its time and its voting
/// buttons with it. Opened once its time has passed, it goes when it's sent, not by itself.
#[test]
fn a_draft_keeps_them() {
    let mut s = sample_session("options-draft");
    let now = s.clock.now;
    written(&mut s);
    s.run("compose.update", &json!({"sendAfter": now + 3600, "expires": now + 7200, "voting": "Yes;No"})).unwrap();
    let was = s.compose.clone().unwrap();
    for (at, goes) in [(now, Some(now + 3600)), (now + 3601, None)] {
        s.set_clock(at, 0);
        if s.compose.is_some() {
            s.run("compose.saveDraft", &json!({})).unwrap();
            s.compose = None;
        }
        s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
        let key = s.list.iter().find(|m| m.subject == "Plans").unwrap().key.to_id();
        s.run("draft.edit", &json!({"key": key})).unwrap();
        let back = s.compose.as_ref().unwrap();
        assert_eq!((&back.options, back.send_after, back.voting.as_str()), (&was.options, goes, "Yes;No"));
        assert_eq!(back.options.sensitivity, Sensitivity::Private);
        s.compose = None;
    }
    done(s);
}

/// In the Outbox (offline, or sent for later), and after Quatrelle stops: what waits still asks for
/// it, and taken back to be changed it does too.
#[test]
fn the_outbox_keeps_them() {
    let (mut s, id) = account("options-outbox", "ews");
    written(&mut s);
    s.run("compose.update", &json!({"sendAfter": NOW + 3600})).unwrap();
    s.run("compose.send", &json!({})).unwrap();
    let store = s.store.as_ref().unwrap().clone();
    assert_eq!((store.outbox(&id)[0].options.clone(), store.outbox(&id)[0].not_before), (asked(), NOW + 3600));
    // The server would send it knowing only of Sent Items: it's said to wait here.
    assert!(s.notices.last().unwrap().text.starts_with("It waits in Quatrelle"), "{:?}", s.notices.last());
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.outbox", &json!({})).unwrap();
    let key = s.list[0].key.to_id();
    s.run("outbox.edit", &json!({"key": key})).unwrap();
    let c = s.compose.as_ref().unwrap();
    assert_eq!(
        (&c.options.send, c.options.sensitivity, c.options.expires, c.send_after),
        (&asked(), Sensitivity::Private, NOW + 7200, Some(NOW + 3600))
    );
    done(s);
}

/// The server offers no receipts: nothing went, the message is open as it was, and the next Send
/// asks; sent anyway, it goes without asking for one.
#[test]
fn a_receipt_that_cant_be_had_is_asked_about() {
    let (mut s, id) = account("options-no-receipt", "");
    written(&mut s);
    let compose = s.compose.as_ref().unwrap().id;
    s.run("compose.send", &json!({})).unwrap();
    assert!(handed(&mut s).2.delivery_receipt);
    s.apply(Event::NoReceipts { account: id.clone(), id: compose });
    let c = s.compose.as_ref().expect("still open");
    assert!(!c.sending && c.error.as_deref().is_some_and(|e| e.starts_with("Not sent: ")), "{:?}", c.error);
    assert!(s.outbox.is_empty() && s.lacks_receipts(&id));
    let held = s.run("compose.send", &json!({})).unwrap();
    assert_eq!(held["check"], json!([{"kind": "noReceipts"}]), "{held}");
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Send { .. })), "sent though asked about");
    s.run("compose.send", &json!({"checked": true})).unwrap();
    assert_eq!(handed(&mut s).2, SendOptions { delivery_receipt: false, ..asked() });
    done(s);
}

#[test]
fn a_message_that_will_have_expired_is_asked_about() {
    let (mut s, _) = account("options-expired", "");
    written(&mut s);
    s.run("compose.update", &json!({"sendAfter": NOW + 9000})).unwrap();
    assert_eq!(s.run("compose.send", &json!({})).unwrap()["check"], json!([{"kind": "expired"}]));
    assert!(s.outbox.is_empty() && s.compose.is_some());
    done(s);
}

/// A folder is of one account: another's, or one that doesn't exist, isn't taken; going from
/// another account, the copy goes in that one's Sent.
#[test]
fn a_copys_folder_is_the_accounts_own() {
    let (mut s, id) = account("options-folder", "");
    written(&mut s);
    for bad in [
        json!({"folder": "Nowhere"}),
        json!({"folder": "Drafts"}),
        json!({"folder": ""}),
        json!(3),
        json!("sent"),
        json!({"folder": "x".repeat(5000)}),
    ] {
        assert!(s.run("compose.update", &json!({"sentCopy": bad})).is_err());
    }
    for bad in [
        json!({"expires": -1}),
        json!({"expires": i64::MAX}),
        json!({"expires": "soon"}),
        json!({"sensitivity": "secret"}),
        json!({"deliveryReceipt": 1}),
    ] {
        assert!(s.run("compose.update", &bad).is_err(), "{bad}");
    }
    let c = s.compose.as_mut().unwrap();
    assert_eq!(c.options.send, asked(), "a refusal changes nothing");
    c.goes_from(&id);
    assert_eq!(c.options.send, asked());
    c.goes_from("another");
    assert_eq!(c.options.send, SendOptions { copy: SentCopy::Usual, ..asked() });
    done(s);
}

/// Gmail files what it sends by itself: another place for the copy isn't offered, and one kept in
/// a draft from elsewhere is let go of, so nothing is promised that won't be done.
#[test]
fn a_server_that_files_its_own_copies_isnt_told_otherwise() {
    let (mut s, id) = account("options-gmail", "gmail");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@example.com", "subject": "Plans", "body": "Here"})).unwrap();
    assert!(s.copy_refusal(&id).is_some());
    assert!(s.run("compose.update", &json!({"sentCopy": "none"})).is_err());
    s.compose.as_mut().unwrap().options.send.copy = SentCopy::None;
    s.run("compose.send", &json!({})).unwrap();
    assert_eq!(handed(&mut s).2.copy, SentCopy::Usual);
    done(s);
}

/// Sent with no copy kept: said once it has gone, as nothing will show it.
#[test]
fn no_copy_kept_is_said() {
    let (mut s, id) = account("options-no-copy", "");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@example.com", "subject": "Plans", "body": "Here", "sentCopy": "none"})).unwrap();
    let compose = s.compose.as_ref().unwrap().id;
    s.run("compose.send", &json!({})).unwrap();
    s.apply(Event::Sent { account: id, id: compose });
    assert_eq!(s.notices.last().unwrap().text, "Message sent. No copy was kept, as you chose");
    done(s);
}
