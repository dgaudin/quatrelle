// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message's sensitivity, expiry, delivery receipt and copy, from the command that
//! sets them to its draft, the Outbox and the network layer; what can't be had said before it
//! goes; and a delivery report matched with what was sent, or with nothing.

use quatrelle_model::{SendOptions, Sensitivity, SentCopy};

use super::*;

/// An IMAP account (or `ews`, `gmail`) with its usual folders and one of its own.
pub(super) fn account(name: &str, kind: &str) -> (Session, String) {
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
    c.goes_from(&id, false);
    assert_eq!(c.options.send, asked());
    c.goes_from("another", false);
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

/// "No copy" chosen, then sent from an account whose server keeps one anyway: the usual place again,
/// so nothing says there's none, and the message's properties are still changed.
#[test]
fn going_from_a_server_that_files_its_own_copies_is_the_usual_again() {
    let (mut s, id) = account("options-to-gmail", "");
    let other = s.run("account.add", &json!({"email": "zoe@gmail.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.accounts.iter_mut().find(|a| a.config.id == other).unwrap().config.smtp.host = "smtp.gmail.com".into();
    let start = |s: &mut Session| {
        s.run("mail.new", &json!({"account": id})).unwrap();
        s.run("compose.update", &json!({"to": "ana@example.com", "subject": "Plans", "body": "Here", "sentCopy": "none"})).unwrap();
    };
    for update in [json!({"account": other}), json!({"account": other, "importance": "high", "sentCopy": "usual"})] {
        start(&mut s);
        s.run("compose.update", &update).unwrap();
        assert_eq!(s.compose.as_ref().unwrap().options.send.copy, SentCopy::Usual, "{update}");
        s.run("compose.discard", &json!({})).unwrap();
    }
    start(&mut s);
    s.set_compose_from(Some(&other), "").unwrap();
    assert_eq!(s.compose.as_ref().unwrap().options.send.copy, SentCopy::Usual);
    s.run("compose.update", &json!({"importance": "high", "sentCopy": "usual"})).unwrap();
    s.take_jobs();
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let compose = s.compose.as_ref().map_or(0, |c| c.id);
    s.apply(Event::Sent { account: other, id: compose });
    assert_eq!(s.notices.last().unwrap().text, "Message sent");
    done(s);
}

/// The folder a draft names for its copy is its server's to write: only one that's offered is
/// taken, and none where the server files its own.
#[test]
fn a_drafts_folder_for_its_copy_is_one_offered() {
    for (kind, named, kept) in [
        ("", "Projects", SentCopy::Folder("Projects".into())),
        ("", "Drafts", SentCopy::Usual),
        ("", "Public Folders/All", SentCopy::Usual),
        ("", "Elsewhere", SentCopy::Usual),
        ("gmail", "Projects", SentCopy::Usual),
    ] {
        let (mut s, id) = account("options-hostile-draft", "");
        written(&mut s);
        let c = s.compose.as_mut().unwrap();
        c.options.send.copy = SentCopy::Folder(named.into());
        let c = c.clone();
        let raw = s.draft_bytes(&c).unwrap().0;
        s.compose = None;
        if kind == "gmail" {
            s.accounts.iter_mut().find(|a| a.config.id == id).unwrap().config.smtp.host = "smtp.gmail.com".into();
        }
        let key = holding(&mut s, &id, "Drafts", 1, "zoe@example.org", "draft@example.org");
        s.store.as_ref().unwrap().write_body(&key, &raw).unwrap();
        s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
        let back = s.compose.as_ref().unwrap();
        assert_eq!(back.options.send, SendOptions { delivery_receipt: true, copy: kept }, "{kind} {named}");
        done(s);
    }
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

/// A folder holding one message.
fn holding(s: &mut Session, id: &str, folder: &str, uid: u32, from: &str, mid: &str) -> MessageKey {
    let key = MessageKey { account: id.into(), folder: folder.into(), validity: 9, uid };
    let from = quatrelle_model::EmailAddress::new("", from);
    let m = Summary { key: key.clone(), subject: format!("In {folder}"), from, message_id: mid.into(), date: NOW - 60, ..Default::default() };
    let st = quatrelle_store::FolderState { validity: 9, uid_next: uid + 1, messages: vec![m], ..Default::default() };
    s.store.as_ref().unwrap().save_folder(id, folder, &st).unwrap();
    s.apply(Event::FolderChanged { account: id.into(), folder: folder.into() });
    s.run("folder.open", &json!({"account": id, "folder": folder})).unwrap();
    key
}

fn report(envelope: &str) -> Vec<u8> {
    format!(
        "From: MAILER-DAEMON@mx.example.com\r\nTo: zoe@example.org\r\nSubject: Report\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/report; report-type=delivery-status; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nWhat became of it.\r\n\
         --b\r\nContent-Type: message/delivery-status\r\n\r\nOriginal-Envelope-Id: {envelope}\r\nReporting-MTA: dns; mx.example.com\r\n\r\n\
         Final-Recipient: rfc822; ana@example.com\r\nAction: delivered\r\nStatus: 2.0.0\r\n\r\n--b--\r\n"
    )
    .into_bytes()
}

/// A report is anyone's to write: it's tied to a message found among those sent from the account,
/// never to one that came in or was thrown away, whoever that one says it's from; and nothing is
/// asked of the network, or changed, for it.
#[test]
fn a_report_is_tied_only_to_what_was_sent() {
    let (mut s, id) = account("options-report", "");
    let sent = holding(&mut s, &id, "Sent", 1, "zoe@example.org", "m1@example.org");
    let filed = holding(&mut s, &id, "Projects", 1, "zoe@example.org", "m2@example.org");
    holding(&mut s, &id, "Trash", 1, "zoe@example.org", "m4@example.org");
    let key = holding(&mut s, &id, "INBOX", 5, "zoe@example.org", "m3@example.org");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.take_jobs();
    for (envelope, tied) in [
        ("m1@example.org", Some(&sent)),
        ("m2@example.org", Some(&filed)),
        ("m3@example.org", None),
        ("m4@example.org", None),
        ("nothing@example.org", None),
    ] {
        s.apply(Event::Body { key: key.clone(), raw: report(envelope) });
        let about = s.about_sent(&key).expect("read as a report");
        assert_eq!(about.sent.as_ref(), tied, "{envelope}");
        assert_eq!(about.report.recipients.len(), 1);
        assert_eq!(about.subject.is_empty(), tied.is_none());
        assert!(!s.take_jobs().iter().any(|j| !matches!(j, Job::SyncFolder { .. })), "asked the network for something");
    }
    // It's believed for those it was sent to, the copy's Bcc among them: anyone who had the message
    // knows its id, and could name someone else.
    let raw = b"From: zoe@example.org\r\nTo: Ana <Ana@example.com>\r\nCc: kai@example.com\r\nBcc: boss@example.com,\r\n lea@example.com\r\n\r\nTo: no@example.com\r\n";
    s.store.as_ref().unwrap().write_body(&sent, raw).unwrap();
    s.apply(Event::Body { key: key.clone(), raw: report("m1@example.org") });
    let about = s.about_sent(&key).unwrap();
    for (who, went) in [("ana@example.com", true), ("KAI@example.com", true), ("lea@example.com", true), ("no@example.com", false), ("", false)] {
        assert_eq!((about.went_to(who), about.may_have_gone_to(who)), (went, false), "{who}");
    }
    // A copy with no Bcc on it: none there on IMAP. A JMAP account's never says them, nor does one not read here:
    // an address in neither To nor Cc may be one.
    let bare = b"From: zoe@example.org\r\nTo: Ana <Ana@example.com>\r\n\r\nHi\r\n";
    let may = |s: &mut Session, raw: Option<&[u8]>, jmap: Option<&str>| {
        s.accounts.iter_mut().find(|a| a.config.id == id).unwrap().config.jmap = jmap.map(str::to_string);
        match raw {
            Some(raw) => s.store.as_ref().unwrap().write_body(&sent, raw).unwrap(),
            None => s.store.as_ref().unwrap().remove_body(&sent),
        }
        s.apply(Event::Body { key: key.clone(), raw: report("m1@example.org") });
        let about = s.about_sent(&key).unwrap();
        assert!(!about.went_to("kim@example.com") && about.went_to("ana@example.com") == raw.is_some());
        about.may_have_gone_to("kim@example.com")
    };
    assert!(!may(&mut s, Some(bare), None) && may(&mut s, None, None));
    assert!(may(&mut s, Some(bare), Some("https://mail.example.org")) && !may(&mut s, Some(raw), Some("https://mail.example.org")));
    // Another message in its place says nothing of a report.
    s.apply(Event::Body { key: key.clone(), raw: b"From: ana@example.com\r\nSubject: Hi\r\n\r\nHi\r\n".to_vec() });
    assert!(s.about_sent(&key).is_none());
    done(s);
}
