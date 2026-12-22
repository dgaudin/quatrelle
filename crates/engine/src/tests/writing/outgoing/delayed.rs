// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Delay Delivery on Exchange and Microsoft 365, where the server keeps the message
//! until its time. Send keeps it in Quatrelle's Outbox only until the network layer has handed
//! it over ([`Event::ServerHolds`]); every other account keeps it there until its time, as before.

use super::*;

/// An account with an Inbox holding one message, made Exchange (`ews`), Microsoft 365 (`graph`)
/// or left IMAP: the session, the account, and the message.
fn account(name: &str, kind: &str) -> (Session, String, MessageKey) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        match kind {
            "ews" => a.config.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into()),
            "graph" => a.config.graph = Some("https://graph.microsoft.com/v1.0".into()),
            "jmap" => a.config.jmap = Some("https://mail.example.org/.well-known/jmap".into()),
            _ => {}
        }
    }
    let folders = vec![
        quatrelle_model::Folder { account: id.clone(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() },
        quatrelle_model::Folder { account: id.clone(), path: "Sent".into(), role: FolderRole::Sent, selectable: true, ..Default::default() },
        quatrelle_model::Folder { account: id.clone(), path: "Outbox".into(), role: FolderRole::Outbox, selectable: true, ..Default::default() },
    ];
    s.store.as_ref().unwrap().save_folders(&id, &folders).unwrap();
    s.apply(Event::Folders { account: id.clone(), folders });
    let key = MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 9, uid: 1 };
    let st = quatrelle_store::FolderState {
        validity: 9,
        uid_next: 2,
        messages: vec![Summary { key: key.clone(), subject: "Hello".into(), date: NOW - 60, ..Default::default() }],
        ..Default::default()
    };
    s.store.as_ref().unwrap().save_folder(&id, "INBOX", &st).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.take_jobs();
    (s, id, key)
}

/// A reply to the message, sent to go in an hour: the compose's id.
fn reply_later(s: &mut Session, key: &MessageKey) -> u64 {
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.apply(Event::Body {
        key: key.clone(),
        raw: b"From: ann@studio.example\r\nSubject: Hello\r\nMessage-ID: <h@studio.example>\r\n\r\nHi\r\n".to_vec(),
    });
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.update", &json!({"body": "Later", "sendAfter": NOW + 3600})).unwrap();
    let done = s.run("compose.send", &json!({})).unwrap();
    assert_eq!(done["sendAfter"], NOW + 3600);
    done["queued"].as_u64().unwrap()
}

/// What's said of a message that goes from here in an hour.
fn waits_here(s: &Session) -> String {
    let when = quatrelle_model::dates::full_time(NOW + 3600, &s.clock);
    format!("It waits in Quatrelle and will be sent {when} (Quatrelle has to be running then)")
}

/// Whether `jobs` set the Replied mark on `key`.
fn marks_replied(jobs: &[Job], key: &MessageKey) -> bool {
    jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::SetFlag { keys, flag: Flag::Answered, on: true, .. }, .. } if keys.contains(key)))
}

/// Exchange and Microsoft 365: Send asks for it to be handed to the server at once, and says when it goes; once
/// the server has it, it's out of Quatrelle's Outbox and the original is marked.
#[test]
fn exchange_and_microsoft_365_hand_it_to_the_server() {
    for kind in ["graph", "ews"] {
        let (mut s, id, key) = account(&format!("delayed-{kind}"), kind);
        let sent = reply_later(&mut s, &key);
        let jobs = s.take_jobs();
        assert!(jobs.iter().any(|j| matches!(j, Job::FlushOutbox { account } if *account == id)), "{kind}: {jobs:?}");
        assert!(!jobs.iter().any(|j| matches!(j, Job::Send { .. })), "{kind}: sent at once");
        assert!(!marks_replied(&jobs, &key), "{kind}: marked before it's anywhere but here");
        let when = quatrelle_model::dates::full_time(NOW + 3600, &s.clock);
        assert_eq!(s.notices.last().unwrap().text, format!("It will be sent {when}"), "{kind}");
        // Kept here until the server has it.
        assert_eq!(s.outbox.len(), 1, "{kind}");
        assert_eq!(s.outbox[0].1.not_before, NOW + 3600, "{kind}");
        // Handed over: the network layer took it out of the Outbox.
        s.store.as_ref().unwrap().outbox_remove(&id, sent).unwrap();
        s.apply(Event::ServerHolds { account: id.clone(), id: sent, at: NOW + 3600 });
        assert!(s.outbox.is_empty(), "{kind}");
        assert!(marks_replied(&s.take_jobs(), &key), "{kind}: the original not marked");
        assert!(!s.notices.iter().any(|n| n.text.contains("couldn't")), "{kind}");
        let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
    }
}

/// Every other account (IMAP, JMAP): kept in Quatrelle's Outbox until its
/// time, as before; nothing asked of the network layer until then.
#[test]
fn other_accounts_keep_it_in_the_outbox() {
    for kind in ["imap", "jmap"] {
        let (mut s, _, key) = account(&format!("delayed-{kind}"), kind);
        assert!(!s.accounts.iter().any(|a| a.config.server_holds_delayed()), "{kind}");
        reply_later(&mut s, &key);
        let jobs = s.take_jobs();
        assert!(!jobs.iter().any(|j| matches!(j, Job::FlushOutbox { .. } | Job::Send { .. })), "{kind}: {jobs:?}");
        assert_eq!(s.outbox.len(), 1, "{kind}");
        assert_eq!(s.notices.last().unwrap().text, waits_here(&s), "{kind}");
        s.run("folder.outbox", &json!({})).unwrap();
        assert!(s.list[0].preview.starts_with("Will be sent"), "{kind}: {}", s.list[0].preview);
        // Its time come: the account is asked to send it, as before.
        s.set_clock(NOW + 3601, 0);
        s.tick();
        assert!(s.take_jobs().iter().any(|j| matches!(j, Job::FlushOutbox { .. })), "{kind}");
        let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
    }
}

/// Offline when it was handed over (or the server busy): still kept here, and shown with its
/// time as before, not as a failure. Refused by the server: shown as not sent, with why.
#[test]
fn held_here_it_shows_its_time_until_refused() {
    let (mut s, id, key) = account("delayed-offline", "graph");
    let sent = reply_later(&mut s, &key);
    s.apply(Event::Queued { account: id.clone(), id: sent, error: "connection refused".into() });
    let store = s.store.as_ref().unwrap().clone();
    let mut item = store.outbox(&id).remove(0);
    item.error = Some("connection refused".into());
    item.attempts = 1;
    store.outbox_update(&id, &item).unwrap();
    s.run("folder.outbox", &json!({})).unwrap();
    assert!(s.list[0].preview.starts_with("Will be sent"), "{}", s.list[0].preview);
    assert!(s.notices.iter().all(|n| !n.text.starts_with("It waits in Quatrelle")), "the server may keep it yet");
    // The server wouldn't keep its time: it waits here for it, as on any other account.
    item.error = Some("kept here: the server didn't keep the time the message is to be sent at".into());
    store.outbox_update(&id, &item).unwrap();
    s.apply(Event::Queued { account: id.clone(), id: sent, error: "the server didn't keep the time".into() });
    assert_eq!(s.notices.last().unwrap().text, waits_here(&s));
    s.run("folder.outbox", &json!({})).unwrap();
    assert!(s.list[0].preview.starts_with("Will be sent"), "{}", s.list[0].preview);
    item.error = Some("refused: the server refused it: ErrorInvalidPropertyValue".into());
    store.outbox_update(&id, &item).unwrap();
    s.apply(Event::SendFailed {
        account: id.clone(),
        id: sent,
        error: "the server refused it: ErrorInvalidPropertyValue".into(),
        unconfirmed: false,
    });
    s.run("folder.outbox", &json!({})).unwrap();
    assert!(s.list[0].preview.starts_with("Not sent yet"), "{}", s.list[0].preview);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The user's word on a message being handed to the server, before this window knows the server
/// has it, and after the worker took it: deleted or opened to be changed, it's to be taken back
/// from there; Send now puts it back in the Outbox. Each asks for a round.
#[test]
fn a_word_said_as_the_server_takes_it_is_heard() {
    let asks = |jobs: &[Job]| jobs.iter().any(|j| matches!(j, Job::FlushOutbox { .. }));
    for taken in [false, true] {
        for does in ["delete", "change", "now"] {
            let what = format!("{does}, taken {taken}");
            let (mut s, id, key) = account(&format!("delayed-word-{does}-{taken}"), "ews");
            let sent = reply_later(&mut s, &key);
            s.take_jobs();
            s.run("folder.outbox", &json!({})).unwrap();
            let row = s.list[0].key.clone();
            s.run("list.open", &json!({"key": row.to_id()})).unwrap();
            let store = s.store.clone().unwrap();
            let item = store.outbox_item(&id, sent).unwrap();
            if taken {
                assert_eq!(store.outbox_hand(&id, &item).unwrap(), quatrelle_store::Handed::Taken);
            }
            match does {
                "delete" => drop(s.delete_outbox_selection().unwrap()),
                "change" => drop(s.edit_outbox(&row).unwrap()),
                _ => drop(s.send_outbox_now(&row).unwrap()),
            }
            assert!(asks(&s.take_jobs()), "{what}: no round asked for");
            let now = store.outbox_item(&id, sent);
            if does == "now" {
                assert!(now.is_some_and(|i| i.not_before == 0) && store.outbox_recalls(&id).is_empty(), "{what}");
                // The worker's word on it, late: it's in the Outbox still.
                s.apply(Event::ServerHolds { account: id.clone(), id: sent, at: NOW + 3600 });
                assert!(store.outbox_item(&id, sent).is_some() && s.outbox.len() == 1, "{what}");
                assert!(!marks_replied(&s.take_jobs(), &key), "{what}");
            } else {
                assert!(now.is_none() && s.outbox.is_empty(), "{what}");
                assert_eq!(store.outbox_recalls(&id), [sent], "{what}");
                assert_eq!(s.compose.as_ref().is_some_and(|c| c.body.contains("Later")), does == "change", "{what}");
            }
            let _ = std::fs::remove_dir_all(store.root());
        }
    }
}
