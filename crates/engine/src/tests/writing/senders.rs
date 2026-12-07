// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: who a message is from (Outlook's From): a shared mailbox, another address.

use super::*;

/// The From button offers the mailboxes an account opens; a reply in a shared mailbox's folder
/// goes from that mailbox, and its draft keeps it. An address typed in is checked, the
/// account's own is no other address, and one sent from is offered next time.
#[test]
fn a_reply_in_a_shared_mailbox_goes_from_it() {
    let mut s = sample_session("send-from");
    assert_eq!(s.senders().iter().filter(|x| x.account == "sample").count(), 1, "the account's own address alone");
    // The Inbox as a shared mailbox's (Exchange marks such folders).
    for f in s.accounts.iter_mut().flat_map(|a| a.folders.iter_mut()).filter(|f| f.path == "INBOX") {
        f.mailbox = Some("support@studio.example".into());
    }
    assert!(s.senders().iter().any(|x| x.account == "sample" && x.from == "support@studio.example"));
    let poster = key_of(&s, "Your proof for the festival poster is ready");
    s.run("list.open", &poster).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().from, "support@studio.example");
    s.run("compose.update", &json!({"body": "On it.\n"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let draft = key_of(&s, "Re: Your proof for the festival poster is ready");
    s.run("draft.edit", &draft).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().from, "support@studio.example", "the draft keeps it");
    s.run("compose.send", &json!({})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    let sent = s.list.iter().find(|m| m.subject == "Re: Your proof for the festival poster is ready").unwrap();
    assert_eq!(sent.from.email, "support@studio.example", "sent from it");
    assert!(s.account("sample").unwrap().config.send_from.is_empty(), "a mailbox the account opens is offered anyway");

    s.run("mail.new", &json!({})).unwrap();
    assert!(s.run("compose.update", &json!({"from": "not an address"})).is_err());
    s.run("compose.update", &json!({"from": "Riley <Riley@studio.example>"})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().from, "", "the account's own address");
    s.run("compose.update", &json!({"from": "Bookings <bookings@studio.example>", "to": "zoe@example.org", "subject": "Dates"})).unwrap();
    s.run("compose.send", &json!({})).unwrap();
    assert_eq!(s.account("sample").unwrap().config.send_from, ["Bookings <bookings@studio.example>"]);
    assert!(s.senders().iter().any(|x| x.from == "Bookings <bookings@studio.example>"), "offered next time");
    done(s);
}

/// An address is the account's other address or a mailbox it opens, never both, in From: one
/// sent from before the mailbox was opened (in another case, with a name) is offered once, as
/// the mailbox; sending from it then doesn't keep it as another address; the mailbox closed, it
/// is offered as the other address it was.
#[test]
fn an_address_is_another_address_or_a_mailbox_opened_never_both() {
    let mut s = sample_session("send-from-once");
    for a in s.accounts.iter_mut().filter(|a| a.config.id == "sample") {
        a.config.send_from = vec!["Support Team <SUPPORT@studio.example>".into(), "bookings@studio.example".into()];
    }
    let offered = |s: &Session| -> Vec<String> {
        s.senders().iter().filter(|x| x.account == "sample").map(|x| x.email.to_ascii_lowercase()).filter(|e| e.starts_with("support@")).collect()
    };
    assert_eq!(offered(&s), ["support@studio.example"], "another address");
    for f in s.accounts.iter_mut().flat_map(|a| a.folders.iter_mut()).filter(|f| f.path == "INBOX") {
        f.mailbox = Some("support@studio.example".into());
    }
    assert_eq!(offered(&s), ["support@studio.example"], "once, as the mailbox opened");
    let mailbox = s.senders().into_iter().find(|x| x.email.eq_ignore_ascii_case("support@studio.example")).unwrap();
    assert_eq!(mailbox.from, "support@studio.example", "the mailbox's own entry, not the other address's");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"from": "support@studio.example", "to": "zoe@example.org", "subject": "Hours"})).unwrap();
    s.run("compose.send", &json!({})).unwrap();
    let kept = s.account("sample").unwrap().config.send_from.clone();
    assert_eq!(kept, ["Support Team <SUPPORT@studio.example>", "bookings@studio.example"], "not kept again as another address");
    for f in s.accounts.iter_mut().flat_map(|a| a.folders.iter_mut()).filter(|f| f.path == "INBOX") {
        f.mailbox = None;
    }
    assert_eq!(offered(&s), ["support@studio.example"], "closed: the other address it was");
    done(s);
}
