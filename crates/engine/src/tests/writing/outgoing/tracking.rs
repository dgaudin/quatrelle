// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What became of a message sent: its votes counted, each recipient followed, and what doesn't
//! count shown apart, whoever it says it's from.

use quatrelle_model::{EmailAddress, MessageKind};
use quatrelle_store::FolderState;

use super::options::account;
use super::*;
use crate::mime::Report;
use crate::{AsideWhat, Tracking};

mod sources;

const ID: &str = "m1@example.org";

/// The folders' mail as it's added, a number each.
struct Box_ {
    s: Session,
    id: String,
    next: u32,
}

impl Box_ {
    /// A message sent to Ana, Kai and (Cc) Lea, with voting buttons, asking for both receipts.
    fn new(name: &str) -> (Box_, MessageKey) {
        let (mut s, id) = account(name, "ews");
        let mut folders = s.accounts.iter().find(|a| a.config.id == id).unwrap().folders.clone();
        folders.push(quatrelle_model::Folder {
            account: id.clone(),
            path: "Junk".into(),
            role: quatrelle_model::FolderRole::Junk,
            selectable: true,
            ..Default::default()
        });
        s.apply(Event::Folders { account: id.clone(), folders });
        s.take_jobs();
        let mut b = Box_ { s, id, next: 1 };
        let raw = format!(
            "X-Quatrelle-Delivery-Receipt: asked\r\nDisposition-Notification-To: zoe@example.org\r\nFrom: zoe@example.org\r\n\
             To: Ana <ana@example.com>, kai@example.com\r\nCc: lea@example.com\r\nSubject: Lunch?\r\nMessage-ID: <{ID}>\r\n\r\nHi\r\n"
        );
        let sent = b.add("Sent", raw.as_bytes(), -100, |m| m.voting = vec!["Yes".into(), "No".into()]);
        (b, sent)
    }

    fn add(&mut self, folder: &str, raw: &[u8], at: i64, set: impl FnOnce(&mut Summary)) -> MessageKey {
        let key = MessageKey { account: self.id.clone(), folder: folder.into(), validity: 9, uid: self.next };
        self.next += 1;
        let mut m = crate::mime::summary_from_full(raw, key.clone(), Default::default(), 0, NOW + at);
        // Its source here, what it is is known.
        m.kind = crate::mime::message_kind(raw);
        m.date = NOW + at;
        set(&mut m);
        let store = self.s.store.clone().unwrap();
        store.write_body(&key, raw).unwrap();
        let mut st: FolderState = store.load_folder(&self.id, folder).unwrap();
        (st.validity, st.uid_next) = (9, self.next);
        st.messages.push(m);
        store.save_folder(&self.id, folder, &st).unwrap();
        self.s.apply(Event::FolderChanged { account: self.id.clone(), folder: folder.into() });
        key
    }

    fn vote(&mut self, folder: &str, from: &str, choice: &str, at: i64) -> MessageKey {
        let raw = format!("From: {from}\r\nSubject: {choice}: Lunch?\r\nIn-Reply-To: <{ID}>\r\n\r\n");
        self.add(folder, raw.as_bytes(), at, |m| m.vote = choice.into())
    }

    fn track(&mut self, sent: &MessageKey) -> Tracking {
        self.s.run("mail.tracking", &json!({"key": sent.to_id()})).unwrap();
        self.s.tracking(sent).unwrap().clone()
    }
}

fn delivery(from: &str, said: &[(&str, &str)]) -> Vec<u8> {
    let who: String = said.iter().map(|(who, action)| format!("\r\nFinal-Recipient: rfc822; {who}\r\nAction: {action}\r\n")).collect();
    format!(
        "From: {from}\r\nSubject: Report\r\nContent-Type: multipart/report; report-type=delivery-status; boundary=b\r\n\r\n\
         --b\r\nContent-Type: message/delivery-status\r\n\r\nOriginal-Envelope-Id: {ID}\r\n{who}\r\n--b--\r\n"
    )
    .into_bytes()
}

fn receipt(from: &str, what: &str, head: &str) -> Vec<u8> {
    format!(
        "{head}From: {from}\r\nSubject: Read\r\nContent-Type: multipart/report; report-type=disposition-notification; boundary=b\r\n\r\n\
         --b\r\nContent-Type: message/disposition-notification\r\n\r\nFinal-Recipient: rfc822; ana@example.com\r\nOriginal-Message-ID: <{ID}>\r\n\
         Disposition: manual-action/MDN-sent-manually; {what}\r\n\r\n--b--\r\n"
    )
    .into_bytes()
}

fn votes(t: &Tracking) -> Vec<(&str, usize)> {
    t.tally()
}

/// Each recipient's last answer counts, once; anyone else's is shown apart, as is one of a choice
/// that isn't the message's.
#[test]
fn the_votes_of_its_recipients_are_counted() {
    let (mut b, sent) = Box_::new("track-votes");
    b.vote("INBOX", "ana@example.com", "No", -50);
    b.vote("Projects", "Ana <ANA@example.com>", "Yes", -40);
    b.vote("INBOX", "eve@evil.example", "No", -30);
    b.vote("INBOX", "kai@example.com", "Perhaps", -30);
    // Its property not kept on the way, the subject says it; an automatic reply isn't one.
    b.add("INBOX", format!("From: lea@example.com\r\nSubject: no: Lunch?\r\nIn-Reply-To: <{ID}>\r\n\r\n").as_bytes(), -20, |_| {});
    b.add(
        "INBOX",
        format!("From: kai@example.com\r\nSubject: Yes: away\r\nAuto-Submitted: auto-replied\r\nIn-Reply-To: <{ID}>\r\n\r\n").as_bytes(),
        -20,
        |_| {},
    );
    // A vote on another message of the same subject; and in Junk, one that would count.
    b.add("INBOX", b"From: kai@example.com\r\nSubject: Yes: Lunch?\r\nIn-Reply-To: <other@example.org>\r\n\r\n", -10, |m| m.vote = "Yes".into());
    b.vote("Junk", "kai@example.com", "Yes", -10);
    let t = b.track(&sent);
    assert_eq!((votes(&t), t.unanswered()), (vec![("Yes", 1), ("No", 1)], 1));
    assert_eq!(t.people.iter().map(|p| p.who.email.as_str()).collect::<Vec<_>>(), ["ana@example.com", "kai@example.com", "lea@example.com"]);
    assert_eq!(t.others.len(), 1);
    assert_eq!((t.others[0].who.as_str(), &t.others[0].said.what), ("eve@evil.example", &AsideWhat::Vote("No".into())));
    // An answer that comes while it's shown counts at once when asked; nothing was sent or changed.
    b.s.take_jobs();
    b.vote("INBOX", "kai@example.com", "No", 5);
    assert_eq!(votes(&b.track(&sent)), [("Yes", 1), ("No", 2)]);
    assert!(b.s.take_jobs().is_empty());
    done(b.s);
}

/// A listing that doesn't say what a vote answers: its source does.
#[test]
fn a_vote_listed_without_what_it_answers_is_read() {
    let (mut b, sent) = Box_::new("track-silent");
    for (from, answers) in [("ana@example.com", ID), ("kai@example.com", "other@example.org")] {
        let raw = format!("From: {from}\r\nSubject: Yes: Lunch?\r\nReferences: <{answers}>\r\n\r\n");
        b.add("INBOX", raw.as_bytes(), -10, |m| {
            m.vote = "Yes".into();
            m.references.clear();
        });
    }
    let t = b.track(&sent);
    assert_eq!((votes(&t), t.people[0].vote.is_some()), (vec![("Yes", 1), ("No", 0)], true));
    done(b.s);
}

/// What the reports say, for those it was sent to; read once stays read, and a delay ends with
/// what came of it, in whatever order they came.
#[test]
fn each_recipient_is_followed() {
    let (mut b, sent) = Box_::new("track-reports");
    b.add("INBOX", &delivery("postmaster@mx.example", &[("ana@example.com", "delivered"), ("kai@example.com", "failed")]), -50, |_| {});
    b.add("INBOX", &delivery("postmaster@mx.example", &[("kai@example.com", "delayed"), ("nobody@evil.example", "failed")]), -40, |_| {});
    b.add("INBOX", &receipt("ana@example.com", "displayed", ""), -30, |_| {});
    b.add("Trash", &receipt("ana@example.com", "deleted", ""), -20, |_| {});
    b.add("INBOX", &receipt("lea@example.com", "deleted", ""), -20, |_| {});
    // Names Ana, but it's from someone else.
    b.add("INBOX", &receipt("eve@evil.example", "displayed", ""), -10, |_| {});
    let t = b.track(&sent);
    let said: Vec<_> = t.people.iter().map(|p| (p.delivery.as_ref().map(|d| d.what), p.reading.as_ref().map(|r| (r.what, r.at - NOW)))).collect();
    assert_eq!(said, [(Some(Report::Delivered), Some((Report::Displayed, -30))), (Some(Report::Failed), None), (None, Some((Report::Deleted, -20)))]);
    let others: Vec<&str> = t.others.iter().map(|o| o.who.as_str()).collect();
    assert_eq!(others, ["eve@evil.example", "nobody@evil.example"]);
    assert!(t.asked_delivery && t.asked_reading && !t.bcc_unsaid && !t.cut && t.to_come == 0);
    done(b.s);
}

/// One the receiving server says isn't from who it says counts for nothing, vote or receipt.
#[test]
fn a_forged_sender_counts_for_nothing() {
    let (mut b, sent) = Box_::new("track-forged");
    let failed = "Authentication-Results: mx.example.org; dmarc=fail header.from=example.com\r\n";
    b.add("INBOX", &receipt("ana@example.com", "displayed", failed), -30, |_| {});
    b.add("INBOX", format!("{failed}From: ana@example.com\r\nSubject: Yes: Lunch?\r\nIn-Reply-To: <{ID}>\r\n\r\n").as_bytes(), -20, |_| {});
    let t = b.track(&sent);
    assert_eq!((votes(&t), t.people[0].reading.is_none()), (vec![("Yes", 0), ("No", 0)], true));
    assert!(t.others.len() == 2 && t.others.iter().all(|o| o.unconfirmed && o.who == "ana@example.com"));
    done(b.s);
}

/// A report that names many people, and many reports: what's kept is bounded, the
/// rest counted.
#[test]
fn a_flood_is_bounded() {
    let (mut b, sent) = Box_::new("track-flood");
    let many: Vec<String> = (0..150).map(|n| format!("p{n}@evil.example")).collect();
    let said: Vec<(&str, &str)> = many.iter().map(|m| (m.as_str(), "failed")).collect();
    b.add("INBOX", &delivery("postmaster@evil.example", &said), -50, |_| {});
    let t = b.track(&sent);
    assert_eq!((t.others.len(), t.more_others), (100, 50));
    assert!(t.people.iter().all(|p| p.delivery.is_none()) && !t.cut);
    // More reports than are read at a time: it says some may be missing.
    for n in 0..25 {
        b.add("INBOX", &delivery("postmaster@evil.example", &[("ana@example.com", "delivered")]), -40 + n, |_| {});
    }
    assert!(b.track(&sent).cut);
    done(b.s);
}

/// A report of the message that isn't on this computer is asked for once, and read when it comes;
/// one that has nothing to do with it isn't asked for. A receipt the server itself knows for one
/// counts no sooner.
#[test]
fn reports_not_here_yet_are_asked_for_once() {
    let (mut b, sent) = Box_::new("track-missing");
    let late = delivery("postmaster@mx.example", &[("ana@example.com", "delivered")]);
    let key = b.add("INBOX", &late, -50, |m| {
        m.subject = "Delivered: Lunch?".into();
        m.kind = MessageKind::Delivered;
    });
    let other = b.add("INBOX", &late, -50, |m| (m.subject, m.kind) = ("Delivered: Budget".into(), MessageKind::Delivered));
    let read = receipt("kai@example.com", "displayed", "");
    let known = b.add("INBOX", &read, -40, |m| (m.in_reply_to, m.kind) = (ID.into(), MessageKind::ReadReceipt));
    let store = b.s.store.clone().unwrap();
    for k in [&key, &other, &known] {
        store.remove_body(k);
    }
    b.s.take_jobs();
    let t = b.track(&sent);
    assert_eq!((t.to_come, t.people[0].delivery.is_none(), t.people[1].reading.is_none()), (2, true, true));
    let asked = b.s.take_jobs();
    let asks = |key: &MessageKey| asked.iter().any(|j| matches!(j, Job::FetchBody { key: k } if k == key));
    assert!(asked.len() == 2 && asks(&key) && asks(&known), "{asked:?}");
    b.track(&sent);
    assert!(b.s.take_jobs().is_empty(), "asked once");
    for (key, raw) in [(key, late), (known, read)] {
        store.write_body(&key, &raw).unwrap();
        b.s.apply(Event::Body { key, raw });
    }
    let t = b.s.tracking(&sent).unwrap();
    assert_eq!((t.to_come, t.people[0].delivery.as_ref().map(|d| d.what)), (0, Some(Report::Delivered)));
    assert!(t.people[1].reading.is_some());
    done(b.s);
}

/// Shown when the message is, for one that asked for something; not for mail received, nor for one
/// that asked nothing until it's asked about.
#[test]
fn a_message_that_asked_for_nothing_isnt_followed_by_itself() {
    let (mut b, sent) = Box_::new("track-shown");
    b.vote("INBOX", "ana@example.com", "Yes", -10);
    let plain = b.add("Sent", b"From: zoe@example.org\r\nTo: ana@example.com\r\nMessage-ID: <m2@example.org>\r\n\r\nHi\r\n", -5, |_| {});
    let got = b.add("INBOX", b"From: ana@example.com\r\nDisposition-Notification-To: ana@example.com\r\n\r\nHi\r\n", -5, |_| {});
    let id = b.id.clone();
    b.s.run("folder.open", &json!({"account": id, "folder": "Sent"})).unwrap();
    b.s.run("list.open", &json!({"key": sent.to_id()})).unwrap();
    assert_eq!(b.s.tracking(&sent).map(|t| t.tally()[0].1), Some(1));
    b.s.run("list.open", &json!({"key": plain.to_id()})).unwrap();
    assert!(b.s.tracking(&plain).is_none() && b.s.tracking(&sent).is_none(), "let go once it isn't shown");
    let said = b.s.run("mail.tracking", &json!({})).unwrap();
    assert_eq!((said["people"][0]["email"].as_str(), said["people"][0]["delivery"].is_null()), (Some("ana@example.com"), true));
    assert!(b.s.tracking(&plain).is_some());
    assert!(b.s.run("mail.tracking", &json!({"key": got.to_id()})).is_err());
    done(b.s);
}

/// Where the window has a thread for it, nothing is looked through on its own; a source that
/// breaks the parser is one that says nothing.
#[test]
fn it_is_worked_out_away_from_the_window() {
    let (mut b, sent) = Box_::new("track-away");
    let broken = b.vote("INBOX", "ana@example.com", "Yes", -10);
    b.vote("INBOX", "kai@example.com", "No", -10);
    b.s.defer_bodies(true);
    let waits = b.s.run("mail.tracking", &json!({"key": sent.to_id()})).unwrap();
    assert!(waits["waiting"] == true && b.s.tracking_waits(&sent) && b.s.tracking(&sent).is_none());
    let mut work = b.s.take_track_work().unwrap();
    assert!(b.s.take_track_work().is_none(), "one at a time");
    work.breaks = Some(broken);
    b.s.finish_tracking(work.run());
    let t = b.s.tracking(&sent).unwrap();
    assert_eq!((t.tally()[1].1, t.people.len()), (1, 3));
    assert!(b.s.take_track_work().is_none(), "nothing changed since");
    done(b.s);
}

/// An account taken away leaves nothing of it, even with a look under way.
#[test]
fn nothing_stays_after_its_account() {
    let (mut b, sent) = Box_::new("track-gone");
    b.vote("INBOX", "ana@example.com", "Yes", -10);
    b.track(&sent);
    b.s.defer_bodies(true);
    b.vote("INBOX", "kai@example.com", "No", -5);
    b.s.run("mail.tracking", &json!({"key": sent.to_id()})).unwrap();
    let work = b.s.take_track_work().unwrap();
    let id = b.id.clone();
    b.s.run("account.remove", &json!({"account": id})).unwrap();
    assert!(b.s.tracking(&sent).is_none());
    b.s.finish_tracking(work.run());
    assert!(b.s.tracking(&sent).is_none() && b.s.take_track_work().is_none());
    done(b.s);
}
