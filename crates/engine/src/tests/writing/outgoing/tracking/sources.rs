// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What became of a message sent: nothing counts before its source was read, nor what's about
//! another message of the conversation; what's asked of the server for it, and how little is read
//! again as mail comes in.

use super::*;

fn fetched(b: &mut Box_) -> Vec<MessageKey> {
    let of = |j: Job| if let Job::FetchBody { key } = j { Some(key) } else { None };
    b.s.take_jobs().into_iter().filter_map(of).collect()
}

/// A vote and a receipt as Ana that her domain disowns, not on this computer: neither counts,
/// both are asked for, and once here they're shown apart.
#[test]
fn nothing_counts_before_its_source_is_read() {
    let (mut b, sent) = Box_::new("track-unread");
    let failed = "Authentication-Results: mx.example.org; dmarc=fail header.from=example.com\r\n";
    let vote = format!("{failed}From: ana@example.com\r\nSubject: Yes: Lunch?\r\nIn-Reply-To: <{ID}>\r\n\r\n").into_bytes();
    let read = receipt("ana@example.com", "displayed", failed);
    let mut keys = vec![b.add("INBOX", &vote, -20, |m| m.vote = "Yes".into())];
    keys.push(b.add("INBOX", &read, -10, |m| (m.kind, m.in_reply_to) = (MessageKind::ReadReceipt, ID.into())));
    let store = b.s.store.clone().unwrap();
    keys.iter().for_each(|k| store.remove_body(k));
    b.s.take_jobs();
    let t = b.track(&sent);
    assert_eq!((votes(&t), t.people[0].reading.is_none(), t.to_come), (vec![("Yes", 0), ("No", 0)], true, 2));
    let mut asked = fetched(&mut b);
    asked.sort();
    assert_eq!(asked, keys);
    for (key, raw) in keys.into_iter().zip([vote, read]) {
        store.write_body(&key, &raw).unwrap();
        b.s.apply(Event::Body { key, raw });
    }
    let t = b.s.tracking(&sent).unwrap();
    assert_eq!((votes(t), t.people[0].reading.is_none(), t.to_come), (vec![("Yes", 0), ("No", 0)], true, 0));
    assert!(t.others.len() == 2 && t.others.iter().all(|o| o.unconfirmed));
    done(b.s);
}

/// Two polls in one conversation: the answer to the second isn't one to the first, though it
/// names both; what names no message but its references answers the last of them.
#[test]
fn an_answer_to_another_poll_of_the_conversation_isnt_one_to_this() {
    let (mut b, sent) = Box_::new("track-two-polls");
    b.vote("INBOX", "ana@example.com", "Yes", -50);
    let other = |from: &str, answers: &str| format!("From: {from}\r\nSubject: No: Lunch?\r\n{answers}\r\n\r\n");
    b.add(
        "INBOX",
        other("ana@example.com", &format!("In-Reply-To: <poll2@example.org>\r\nReferences: <{ID}> <poll2@example.org>")).as_bytes(),
        -40,
        |m| m.vote = "No".into(),
    );
    b.add("INBOX", other("kai@example.com", &format!("References: <{ID}> <poll2@example.org>")).as_bytes(), -40, |m| m.vote = "No".into());
    b.add("INBOX", other("lea@example.com", &format!("References: <poll0@example.org> <{ID}>")).as_bytes(), -40, |m| m.vote = "No".into());
    assert_eq!(votes(&b.track(&sent)), [("Yes", 1), ("No", 1)]);
    done(b.s);
}

/// A receipt that names its message is of that one alone, whatever its header refers to.
#[test]
fn a_receipt_is_of_the_message_it_names() {
    let (mut b, sent) = Box_::new("track-other-receipt");
    let about_another =
        String::from_utf8(receipt("ana@example.com", "displayed", &format!("References: <{ID}> <poll2@example.org>\r\nIn-Reply-To: <{ID}>\r\n")))
            .unwrap()
            .replace(&format!("Original-Message-ID: <{ID}>"), "Original-Message-ID: <poll2@example.org>");
    b.add("INBOX", about_another.as_bytes(), -30, |_| {});
    let t = b.track(&sent);
    assert!(t.people[0].reading.is_none() && t.others.is_empty());
    done(b.s);
}

/// Recipients a report names past those read may be the message's own: said to be missing, not
/// to be strangers.
#[test]
fn a_report_too_long_to_read_whole_says_some_may_be_missing() {
    let (mut b, sent) = Box_::new("track-long-report");
    let many: Vec<String> = (0..250).map(|n| format!("p{n}@example.com")).collect();
    let said: Vec<(&str, &str)> = many.iter().map(|m| (m.as_str(), "failed")).collect();
    b.add("INBOX", &delivery("postmaster@mx.example", &said), -50, |_| {});
    let t = b.track(&sent);
    assert_eq!((t.others.len(), t.more_others, t.cut), (100, 100, true));
    done(b.s);
}

/// Twenty for a message shown, whatever comes back; what couldn't be had gives its place.
#[test]
fn twenty_are_asked_for_and_no_more() {
    let (mut b, sent) = Box_::new("track-twenty");
    let late = delivery("postmaster@mx.example", &[("ana@example.com", "delivered")]);
    let store = b.s.store.clone().unwrap();
    for n in 0..60 {
        let k = b.add("INBOX", &late, -100 + n, |m| (m.subject, m.kind) = ("Delivered: Lunch?".into(), MessageKind::Delivered));
        store.remove_body(&k);
    }
    b.s.take_jobs();
    b.track(&sent);
    let first = fetched(&mut b);
    assert_eq!(first.len(), 20);
    // Five fail, the others come: five more are asked for, not fifteen.
    for (n, key) in first.iter().cloned().enumerate() {
        if n < 5 {
            b.s.apply(Event::BodyFailed { key, error: "gone".into() });
        } else {
            store.write_body(&key, &late).unwrap();
            b.s.apply(Event::Body { key, raw: late.clone() });
        }
    }
    let more = fetched(&mut b);
    assert_eq!(more.len(), 5);
    assert!(more.iter().all(|k| !first.contains(k)));
    done(b.s);
}

/// A failure notice of another subject, that answers nothing by its row: asked for by who it's from.
#[test]
fn a_mail_systems_notice_is_asked_for_whatever_its_subject() {
    let (mut b, sent) = Box_::new("track-daemon");
    let raw = delivery("MAILER-DAEMON@mx.example", &[("kai@example.com", "failed")]);
    let store = b.s.store.clone().unwrap();
    let notice = |b: &mut Box_, from: &str| {
        let k = b.add("INBOX", &raw, -50, |m| {
            (m.subject, m.bulk, m.kind) = ("Undelivered Mail Returned to Sender".into(), true, MessageKind::Unknown);
            m.from.email = from.into();
        });
        store.remove_body(&k);
        k
    };
    let ours = notice(&mut b, "MAILER-DAEMON@mx.example");
    notice(&mut b, "news@example.net");
    b.s.take_jobs();
    b.track(&sent);
    assert_eq!(fetched(&mut b), [ours]);
    done(b.s);
}

/// A message in an ordinary folder with the user's address in its From, that its domain disowns,
/// isn't one they sent.
#[test]
fn a_forged_message_from_me_isnt_one_i_sent() {
    let (mut b, _) = Box_::new("track-not-mine");
    let id = b.id.clone();
    b.s.run("folder.open", &json!({"account": id, "folder": "Projects"})).unwrap();
    let checks = [("dmarc=fail", false), ("dmarc=pass", true)];
    let keys = checks.map(|(check, mine)| {
        let raw = format!(
            "Authentication-Results: mx.example.org; {check}\r\nFrom: zoe@example.org\r\nTo: ana@example.com\r\nSubject: Is it {mine}?\r\nMessage-ID: <{mine}@x>\r\n\r\nHi\r\n"
        );
        b.add("Projects", raw.as_bytes(), -5, |_| {})
    });
    for ((check, mine), k) in checks.into_iter().zip(keys) {
        let said = b.s.run("mail.tracking", &json!({"key": k.to_id()}));
        assert_eq!(said.is_ok(), mine, "not shown, {check}: {said:?}");
        b.s.run("list.open", &json!({"key": k.to_id()})).unwrap();
        assert_eq!(b.s.is_sent_copy(&k), mine, "{check}");
        assert_eq!(b.s.run("mail.tracking", &json!({"key": k.to_id()})).is_ok(), mine, "{check}");
    }
    done(b.s);
}

/// Public folders aren't looked through.
#[test]
fn public_folders_are_left_out() {
    let (mut b, sent) = Box_::new("track-public");
    let mut folders = b.s.accounts.iter().find(|a| a.config.id == b.id).unwrap().folders.clone();
    let path = format!("{}/Polls", quatrelle_model::PUBLIC_FOLDERS);
    folders.push(quatrelle_model::Folder { account: b.id.clone(), path: path.clone(), selectable: true, ..Default::default() });
    b.s.apply(Event::Folders { account: b.id.clone(), folders });
    b.vote(&path, "ana@example.com", "Yes", -50);
    assert_eq!(votes(&b.track(&sent)), [("Yes", 0), ("No", 0)]);
    done(b.s);
}

/// While it's shown, a look is made again when mail of its own account changed, once a minute at
/// most, and one whose message isn't shown any more is stopped.
#[test]
fn it_is_looked_at_again_for_its_own_account_and_no_oftener_than_a_minute() {
    let (mut b, sent) = Box_::new("track-pace");
    let other = b.s.run("account.add", &json!({"email": "zoe@example.com", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let inbox = quatrelle_model::Folder {
        account: other.clone(),
        path: "INBOX".into(),
        role: quatrelle_model::FolderRole::Inbox,
        selectable: true,
        ..Default::default()
    };
    b.s.apply(Event::Folders { account: other.clone(), folders: vec![inbox] });
    let plain = b.add("Sent", b"From: zoe@example.org\r\nTo: ana@example.com\r\nMessage-ID: <m2@example.org>\r\n\r\nHi\r\n", -5, |_| {});
    let id = b.id.clone();
    b.s.run("folder.open", &json!({"account": id, "folder": "Sent"})).unwrap();
    b.s.run("list.open", &json!({"key": sent.to_id()})).unwrap();
    b.s.defer_bodies(true);
    b.s.clock.now += 1_000;
    assert!(b.s.take_track_work().is_none() && b.s.tracking_due_in().is_none(), "nothing changed");
    // Another account's mail.
    let mine = std::mem::replace(&mut b.id, other);
    b.vote("INBOX", "ana@example.com", "No", -10);
    b.id = mine;
    assert!(b.s.tracking_due_in().is_none() && b.s.take_track_work().is_none(), "another account's mail");
    b.vote("INBOX", "ana@example.com", "Yes", -10);
    let work = b.s.take_track_work().expect("its own account's mail");
    b.s.finish_tracking(work.run());
    assert_eq!(votes(b.s.tracking(&sent).unwrap()), [("Yes", 1), ("No", 0)]);
    b.vote("INBOX", "kai@example.com", "Yes", -10);
    assert_eq!((b.s.tracking_due_in(), b.s.take_track_work().is_none()), (Some(60), true));
    b.s.clock.now += 60;
    let work = b.s.take_track_work().expect("a minute later");
    let stop = work.stop();
    b.s.run("list.open", &json!({"key": plain.to_id()})).unwrap();
    assert!(b.s.take_track_work().is_none() && stop.load(std::sync::atomic::Ordering::Relaxed), "stopped for the next message");
    b.s.finish_tracking(work.run());
    assert!(b.s.tracking(&sent).is_none());
    done(b.s);
}

/// A message sent signed that asked for nothing is looked for once asked about, and not before.
#[test]
fn a_protected_message_that_asked_for_nothing_isnt_followed() {
    for (asks, followed) in [("", false), ("Disposition-Notification-To: zoe@example.org\r\n", true)] {
        let (mut b, _) = Box_::new("track-protected");
        let raw = format!("{asks}From: zoe@example.org\r\nTo: ana@example.com\r\nMessage-ID: <m2@example.org>\r\n\r\nHi\r\n");
        let sent = b.add("Sent", raw.as_bytes(), -50, |m| m.smime = quatrelle_model::Smime::Signed);
        let read = String::from_utf8(receipt("ana@example.com", "displayed", "")).unwrap().replace(ID, "m2@example.org");
        b.add("INBOX", read.as_bytes(), -10, |_| {});
        let id = b.id.clone();
        b.s.run("folder.open", &json!({"account": id, "folder": "Sent"})).unwrap();
        b.s.run("list.open", &json!({"key": sent.to_id()})).unwrap();
        assert_eq!(b.s.tracking(&sent).is_some_and(|t| t.people[0].reading.is_some()), followed, "{asks}");
        b.s.clock.now += 1_000;
        b.add("INBOX", b"From: ana@example.com\r\n\r\nHi\r\n", 0, |_| {});
        b.s.defer_bodies(true);
        assert_eq!(b.s.take_track_work().is_some(), followed, "{asks}");
        done(b.s);
    }
}

/// Replies of its recipients listed before votes were asked for don't say whether they're votes:
/// one whose subject does is read, another makes the count a partial one.
#[test]
fn replies_that_dont_say_make_the_count_partial() {
    let (mut b, sent) = Box_::new("track-partial");
    let reply = |from: &str, subject: &str| format!("From: {from}\r\nSubject: {subject}\r\nIn-Reply-To: <{ID}>\r\n\r\n");
    let listed = |m: &mut Summary| (m.in_reply_to, m.references) = Default::default();
    b.add("INBOX", reply("ana@example.com", "Yes: Lunch?").as_bytes(), -20, listed);
    b.add("INBOX", reply("eve@evil.example", "Re: Lunch?").as_bytes(), -20, listed);
    let t = b.track(&sent);
    assert_eq!((votes(&t), t.partial), (vec![("Yes", 1), ("No", 0)], false));
    b.add("INBOX", reply("kai@example.com", "Re: Lunch?").as_bytes(), -20, listed);
    assert!(b.track(&sent).partial);
    done(b.s);
}

/// Sent again, a message asks for the delivery receipt its copy says it asked for.
#[test]
fn sent_again_it_asks_for_its_delivery_receipt_again() {
    let (mut b, sent) = Box_::new("track-again");
    b.s.run("mail.resend", &json!({"key": sent.to_id()})).unwrap();
    let c = b.s.compose.as_ref().unwrap();
    assert!(c.options.send.delivery_receipt && c.read_receipt);
    done(b.s);
}

/// How long a look takes in an account of 200,000 messages, the first and once one came in:
/// `cargo test --release -p quatrelle-engine --lib tracking::sources::measure -- --ignored --nocapture`.
#[test]
#[ignore = "a measure, in release"]
fn measure() {
    let (mut b, sent) = Box_::new("track-measure");
    let store = b.s.store.clone().unwrap();
    let mut folders = b.s.accounts.iter().find(|a| a.config.id == b.id).unwrap().folders.clone();
    for f in 0..20u32 {
        let path = format!("Big{f}");
        let messages = (1..=10_000u32)
            .map(|n| Summary {
                key: MessageKey { account: b.id.clone(), folder: path.clone(), validity: 9, uid: n },
                message_id: format!("b{f}.{n}@example.net"),
                in_reply_to: if n % 2 == 0 { format!("b{f}.{}@example.net", n - 1) } else { String::new() },
                references: (0..n % 5).map(|r| format!("r{f}.{n}.{r}@example.net")).collect(),
                subject: format!("Re: Subject number {n} about something ordinary"),
                from: EmailAddress::new("Somebody", format!("p{}@example.net", n % 500)),
                to: vec![EmailAddress::new("Zoe", "zoe@example.org")],
                date: NOW - i64::from(n) * 60,
                preview: "A preview of the message, of the length a preview has in a list, more or less a line or two of it.".into(),
                bulk: n % 3 == 0,
                ..Default::default()
            })
            .collect();
        store.save_folder(&b.id, &path, &FolderState { validity: 9, uid_next: 10_001, messages, ..Default::default() }).unwrap();
        folders.push(quatrelle_model::Folder { account: b.id.clone(), path, selectable: true, ..Default::default() });
    }
    b.s.apply(Event::Folders { account: b.id.clone(), folders });
    b.s.defer_bodies(true);
    for what in ["first look", "one message came", "one message came again"] {
        b.vote("Big3", "ana@example.com", "Yes", -10);
        b.s.run("mail.tracking", &json!({"key": sent.to_id()})).unwrap();
        let work = b.s.take_track_work().unwrap();
        let began = std::time::Instant::now();
        let read = work.run();
        println!("{what}: {:?}", began.elapsed());
        b.s.finish_tracking(read);
        assert_eq!(b.s.tracking(&sent).unwrap().tally()[0].1, 1);
    }
    let peak = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    println!("{}", peak.lines().filter(|l| l.starts_with("VmHWM")).collect::<String>());
    done(b.s);
}
