// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message's signature and what it asks of its sending, together, through all that
//! makes one message of another: a draft and one waiting opened again, one sent again, a reply, a
//! forward, a template put in, another account. Each keeps the right ones and no others.

use quatrelle_model::{Sensitivity, SentCopy};

use super::look::look_of;
use super::*;
use crate::tests::writing::drafts::again::{put, taken};
use crate::{Compose, MessageOptions};

const WORK: &str = "Riley Moreno\nStudio Lantern";

/// Three signatures: `account` puts Work in new messages, Short in replies and forwards, Desk in
/// neither.
fn three(s: &mut Session, account: &str) {
    for (name, text) in [("Work", WORK), ("Short", "R."), ("Desk", "The front desk\n+1 555 0100")] {
        s.run("signatures.save", &json!({"name": name, "signature": text})).unwrap();
    }
    s.run("account.signatures", &json!({"account": account, "newMessages": "Work", "replies": "Short"})).unwrap();
}

fn signed(name: &str) -> Session {
    let mut s = sample_session(name);
    three(&mut s, "sample");
    s
}

fn at(s: &Session) -> &Compose {
    s.compose.as_ref().expect("being written")
}

/// The name of the signature the message has, and how many of the three stand in what's written
/// over the original.
fn signature(s: &Session) -> (Option<String>, usize) {
    let c = at(s);
    let id = c.signature_there(&s.quote_words);
    let name = s.signatures().iter().find(|x| Some(x.id.as_str()) == id).map(|x| x.name.clone());
    let own = c.body.split("From: ").next().unwrap_or_default();
    (name, own.lines().filter(|l| ["Riley Moreno", "R.", "The front desk"].contains(l)).count())
}

fn is(name: &str) -> (Option<String>, usize) {
    (Some(name.into()), 1)
}

/// A new message with another signature than its account's, and all that can be asked for.
fn written(s: &mut Session) -> MessageOptions {
    s.run("mail.new", &json!({})).unwrap();
    assert_eq!(signature(s), is("Work"));
    s.run("compose.insertSignature", &json!({"signature": "Desk"})).unwrap();
    s.run(
        "compose.update",
        &json!({"to": "ana@soundlab.example", "bcc": "boss@studio.example", "subject": "Together", "sensitivity": "confidential",
            "expires": NOW + 7200, "deliveryReceipt": true, "readReceipt": true, "importance": "high", "sentCopy": "none"}),
    )
    .unwrap();
    at(s).options.clone()
}

/// A draft opened again has both, its signature known to be changed for another; so has a message
/// taken back from the Outbox, once Quatrelle has stopped and started.
#[test]
fn a_draft_and_one_waiting_keep_both() {
    let mut s = signed("together-draft");
    let asked = written(&mut s);
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let key = s.list.iter().find(|m| m.subject == "Together").unwrap().key.to_id();
    s.run("draft.edit", &json!({"key": key})).unwrap();
    assert_eq!((signature(&s), &at(&s).options), (is("Desk"), &asked));
    s.run("compose.insertSignature", &json!({"signature": "Short"})).unwrap();
    assert_eq!((signature(&s), &at(&s).options), (is("Short"), &asked), "the options stay as the signature changes");
    done(s);

    let (mut s, id) = super::options::account("together-outbox", "");
    three(&mut s, &id);
    let asked = written(&mut s);
    s.run("compose.update", &json!({"sendAfter": NOW + 3600})).unwrap();
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let store = s.store.as_ref().unwrap().clone();
    drop(s);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.outbox", &json!({})).unwrap();
    let key = s.list.first().expect("waiting").key.to_id();
    s.run("outbox.edit", &json!({"key": key})).unwrap();
    let c = at(&s);
    assert_eq!((signature(&s), &c.options, c.importance, c.read_receipt), (is("Desk"), &asked, 1, true));
    assert_eq!(c.bcc.trim_end_matches("; "), "boss@studio.example");
    done(s);
}

/// One's own confidential message with a signature that isn't the account's: sent again, it has that
/// one alone and stays confidential, and what's kept of the options isn't lost to a draft of it.
#[test]
fn one_sent_again_keeps_its_signature_and_what_it_says_of_itself() {
    let mut s = signed("together-again");
    let raw = b"From: Riley Chen <riley@studio.example>\r\nTo: Ana <ana@soundlab.example>\r\nBcc: Boss <boss@studio.example>\r\n\
Subject: Rates\r\nMessage-ID: <r@studio.example>\r\nSensitivity: Company-Confidential\r\nImportance: high\r\n\
Disposition-Notification-To: riley@studio.example\r\nDate: Tue, 01 Dec 2026 10:00:00 +0000\r\n\r\n\
Here.\r\n\r\nThe front desk\r\n+1 555 0100\r\n";
    put(&mut s, "Sent", 9001, raw);
    let c = taken(&mut s, "mail.resend");
    assert_eq!((signature(&s), c.options.sensitivity, c.importance, c.read_receipt), (is("Desk"), Sensitivity::Confidential, 1, true));
    assert!(c.bcc.contains("boss@studio.example"), "{}", c.bcc);
    s.run("compose.insertSignature", &json!({"signature": "Work"})).unwrap();
    s.run("compose.update", &json!({"deliveryReceipt": true})).unwrap();
    let asked = at(&s).options.clone();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let key = s.list.iter().find(|m| m.subject == "Rates").unwrap().key.to_id();
    s.run("draft.edit", &json!({"key": key})).unwrap();
    assert_eq!((signature(&s), &at(&s).options), (is("Work"), &asked));
    done(s);
}

/// A reply and a forward have the signature for them and ask for nothing: what the message answered
/// says of itself, someone else's or one's own, isn't said of them; nor is it once the draft of a
/// reply, over its original with the same words, is opened again.
#[test]
fn a_reply_and_a_forward_ask_for_nothing_of_the_original() {
    let mut s = signed("together-reply");
    let raw = format!(
        "From: Riley Chen <riley@studio.example>\r\nTo: Ana <ana@soundlab.example>\r\nSubject: Closed\r\nMessage-ID: <c@studio.example>\r\n\
Sensitivity: Private\r\nExpires: Tue, 01 Jan 2036 10:00:00 +0000\r\nImportance: high\r\nDisposition-Notification-To: riley@studio.example\r\n\
Date: Tue, 01 Dec 2026 10:00:00 +0000\r\n\r\nHere.\r\n\r\n{}\r\n\r\nR.\r\n",
        WORK.replace('\n', "\r\n")
    );
    put(&mut s, "INBOX", 9002, raw.as_bytes());
    for command in ["mail.reply", "mail.forward"] {
        s.run(command, &json!({})).unwrap();
        let c = at(&s);
        assert!(c.options.is_plain() && c.importance == 0 && !c.read_receipt, "{command}: {:?}", c.options);
        assert_eq!(signature(&s), is("Short"), "{command}");
        s.compose = None;
    }
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.insertSignature", &json!({"signature": "Desk"})).unwrap();
    s.run("compose.update", &json!({"sensitivity": "personal"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let key = s.list.iter().find(|m| m.subject.ends_with("Closed")).unwrap().key.to_id();
    s.run("draft.edit", &json!({"key": key})).unwrap();
    assert_eq!((signature(&s), at(&s).options.sensitivity, at(&s).options.expires), (is("Desk"), Sensitivity::Personal, 0));
    s.run("compose.insertSignature", &json!({"signature": "Short"})).unwrap();
    assert_eq!(signature(&s), is("Short"));
    assert!(at(&s).body.contains(WORK), "the original's own words are left: {}", at(&s).body);
    done(s);
}

/// A template put in, even one with the signature's words, changes neither what's asked for nor
/// which signature is changed for another; nor does going from another account, whose folders
/// aren't those chosen: the copy goes in its Sent.
#[test]
fn a_template_and_another_account_leave_them() {
    let mut s = signed("together-account");
    let other = s.run("account.add", &json!({"email": "riley@home.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.run("signatures.save", &json!({"name": "Home", "signature": "Riley, at home"})).unwrap();
    s.run("account.signatures", &json!({"account": other, "newMessages": "Home", "replies": "Home"})).unwrap();
    written(&mut s);
    s.run("compose.update", &json!({"sentCopy": {"folder": "Archive"}})).unwrap();
    let asked = at(&s).options.clone();
    assert_eq!(asked.send.copy, SentCopy::Folder("Archive".into()));
    s.run("templates.save", &json!({"title": "Offer", "text": "Our offer.\n\nThe front desk\n+1 555 0100"})).unwrap();
    s.run("compose.insertTemplate", &json!({"title": "Offer", "at": 0})).unwrap();
    assert_eq!(at(&s).options, asked);
    s.run("compose.insertSignature", &json!({"signature": "Work"})).unwrap();
    let c = at(&s);
    assert_eq!(c.body.matches("The front desk").count(), 1, "the template's words stay: {}", c.body);
    assert!(c.body.trim_end().ends_with(WORK), "{}", c.body);
    s.run("compose.update", &json!({"account": other})).unwrap();
    let c = at(&s);
    assert!(c.body.trim_end().ends_with(WORK) && !c.body.contains("at home"), "the signature there stays: {}", c.body);
    assert_eq!(c.options, MessageOptions { send: quatrelle_model::SendOptions { copy: SentCopy::Usual, ..asked.send.clone() }, ..asked });
    // The other account's draft of it knows them too.
    s.run("compose.insertSignature", &json!({})).unwrap();
    let c = at(&s);
    assert!(c.body.trim_end().ends_with("Riley, at home") && !c.body.contains(WORK), "its own, when asked for: {}", c.body);
    done(s);
}

/// The typeface chosen for writing is the writer's words' through all of it, never a signature's,
/// whichever takes the place of which: a template put in, another account, a draft opened again
/// once another was chosen, a reply and a forward with their own. One sent again has the look it
/// went in.
#[test]
fn the_look_chosen_for_writing_is_the_words_and_never_the_signatures() {
    let mut s = signed("together-look");
    let font = |s: &Session, words: &str| look_of(s, words).0;
    let other = s.run("account.add", &json!({"email": "riley@home.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.run("signatures.save", &json!({"name": "Home", "signature": "Riley, at home"})).unwrap();
    s.run("account.signatures", &json!({"account": other, "newMessages": "Home", "replies": "Home"})).unwrap();
    s.run("templates.save", &json!({"title": "Offer", "text": "Our offer."})).unwrap();
    s.run("options.writingLook", &json!({"font": "Georgia"})).unwrap();
    s.run("options.writingLook", &json!({"for": "reply", "font": "Verdana"})).unwrap();

    s.run("mail.new", &json!({})).unwrap();
    let body = at(&s).body.replacen("\n\n", "Hello Ana,\n\n", 1);
    s.run("compose.update", &json!({"to": "ana@soundlab.example", "subject": "Looks", "body": body})).unwrap();
    assert_eq!((font(&s, "Hello Ana").as_deref(), font(&s, "Riley Moreno")), (Some("Georgia"), None));
    for (name, line) in [("Desk", "The front desk"), ("Short", "R."), ("Work", "Riley Moreno")] {
        s.run("compose.insertSignature", &json!({"signature": name})).unwrap();
        assert_eq!((font(&s, "Hello Ana").as_deref(), font(&s, line)), (Some("Georgia"), None), "{name}");
    }
    s.run("compose.insertTemplate", &json!({"title": "Offer", "at": 0})).unwrap();
    assert_eq!((font(&s, "Our offer").as_deref(), font(&s, "Riley Moreno")), (Some("Georgia"), None));
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.run("compose.update", &json!({"account": other})).unwrap();
    s.run("compose.insertSignature", &json!({})).unwrap();
    assert_eq!((font(&s, "Hello Ana").as_deref(), font(&s, "Riley, at home")), (Some("Georgia"), None));
    s.compose = None;

    s.run("options.writingLook", &json!({"font": "Arial"})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let key = s.list.iter().find(|m| m.subject == "Looks").unwrap().key.to_id();
    s.run("draft.edit", &json!({"key": key})).unwrap();
    assert_eq!(signature(&s), is("Work"));
    assert_eq!((font(&s, "Hello Ana").as_deref(), font(&s, "Riley Moreno")), (Some("Georgia"), None), "as it was written");
    s.run("compose.insertSignature", &json!({"signature": "Desk"})).unwrap();
    assert_eq!((font(&s, "Our offer").as_deref(), font(&s, "The front desk")), (Some("Georgia"), None));
    s.compose = None;

    let raw = "From: Riley Chen <riley@studio.example>\r\nTo: Ana <ana@soundlab.example>\r\nSubject: Went\r\nMessage-ID: <w@studio.example>\r\n\
Date: Tue, 01 Dec 2026 10:00:00 +0000\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<div><span style=\"font-family:'Verdana',sans-serif\">It went so.</span></div><div><br></div><div>The front desk</div><div>+1 555 0100</div>\r\n";
    put(&mut s, "Sent", 9003, raw.as_bytes());
    taken(&mut s, "mail.resend");
    assert_eq!(signature(&s), is("Desk"));
    assert_eq!((font(&s, "It went so").as_deref(), font(&s, "The front desk")), (Some("Verdana"), None));
    s.compose = None;
    for command in ["mail.reply", "mail.forward"] {
        s.run(command, &json!({})).unwrap();
        assert_eq!(signature(&s), is("Short"), "{command}");
        let c = at(&s);
        assert_eq!((c.typed.font.as_deref(), c.styles.style(0).font.as_deref()), (Some("Verdana"), Some("Verdana")), "{command}");
        assert_eq!((font(&s, "R."), font(&s, "Subject:")), (None, None), "{command}");
        s.run("compose.insertSignature", &json!({"signature": "Desk"})).unwrap();
        assert_eq!((font(&s, "The front desk"), at(&s).styles.style(0).font.as_deref()), (None, Some("Verdana")), "{command}");
        s.compose = None;
    }
    done(s);
}
