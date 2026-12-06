// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message flagged to follow up while it's written (adapted from upstream
//! d2f0df6) is flagged in Sent once its copy is there, due and reminding as chosen; a reply from
//! someone else marks it complete.

use quatrelle_model::organize::sent_follow_up::{REPLY_WATCHES, ReplyWatch, SentFollowUp};
use quatrelle_model::{FOLLOW_UP_COMPLETE, FieldChange, Folder, ListChange, MessageKind};

use super::*;

/// An IMAP account with an Inbox, Sent and an Archive.
pub(super) fn account(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    folders(
        &mut s,
        &id,
        &[("INBOX", FolderRole::Inbox), ("Drafts", FolderRole::Drafts), ("Sent", FolderRole::Sent), ("Archive", FolderRole::Archive)],
    );
    s.take_jobs();
    (s, id)
}

/// The account's folders, as the server lists them.
fn folders(s: &mut Session, id: &str, list: &[(&str, FolderRole)]) {
    let f = |p: &str, role: FolderRole| Folder { account: id.into(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.into(), folders: list.iter().map(|(p, r)| f(p, *r)).collect() });
}

/// Write to Sam with this follow-up, send it, and say it went: the Message-ID it went with.
fn send(s: &mut Session, id: &str, follow_up: Value) -> String {
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "sam@example.org", "subject": "Budget", "body": "Figures?", "followUp": follow_up})).unwrap();
    s.run("compose.send", &json!({})).unwrap();
    let jobs = s.take_jobs();
    let Some(Job::Send { id: sent, raw, .. }) = jobs.iter().find(|j| matches!(j, Job::Send { .. })) else { panic!("{jobs:?}") };
    let head = String::from_utf8_lossy(raw).to_ascii_lowercase();
    assert!(!head.contains("follow") && !head.contains("x-quatrelle"), "nothing of it in the message: {head}");
    s.apply(Event::Sent { account: id.into(), id: *sent });
    crate::session::written_message_id(raw)
}

/// A message in `folder` at `uid` from `from`, answering `answers` (a Message-ID; empty: none).
fn mail(id: &str, folder: &str, uid: u32, from: &str, message_id: &str, answers: &str) -> Summary {
    Summary {
        key: MessageKey { account: id.into(), folder: folder.into(), validity: 7, uid },
        message_id: message_id.into(),
        from: EmailAddress::new("", from),
        to: vec![EmailAddress::new("", "riley@studio.example")],
        in_reply_to: answers.into(),
        references: if answers.is_empty() { Vec::new() } else { vec!["older@example.org".into(), answers.into()] },
        subject: "Budget".into(),
        date: NOW,
        ..Default::default()
    }
}

/// A sync brings `m` into its folder, saved first as the network layer saves it: its key.
fn file_in(s: &mut Session, m: Summary) -> MessageKey {
    let key = m.key.clone();
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder(&key.account, &key.folder).unwrap_or_default();
    st.validity = 7;
    st.messages.retain(|x| x.key.uid != key.uid);
    st.messages.insert(0, m.clone());
    store.save_folder(&key.account, &key.folder, &st).unwrap();
    let (count, print) = (st.messages.len(), ListChange::print(st.messages.iter().map(|m| m.key.uid)));
    let change = ListChange { validity: 7, upserts: vec![m], removed: Vec::new(), count, print };
    s.apply(Event::FolderSynced { account: key.account.clone(), folder: key.folder.clone(), change: Box::new(change) });
    key
}

/// The message as its folder keeps it.
fn kept(s: &mut Session, key: &MessageKey) -> Summary {
    s.folder_state(&key.account, &key.folder).messages.iter().find(|m| m.key == *key).map(|m| Summary::clone(m)).unwrap()
}

fn ops(s: &mut Session) -> Vec<Op> {
    s.take_jobs().into_iter().filter_map(|j| if let Job::Apply { op, .. } = j { Some(op) } else { None }).collect()
}

/// Flagged while written, due tomorrow with a reminder: nothing is flagged until its copy is in
/// Sent, and then the copy is, on the server too, due tomorrow and reminding then. After a
/// restart it's still watched: mail of the user's own naming it, an out-of-office answer and a
/// list's message change nothing, and a reply from Sam (filed in the Archive by a rule) marks it
/// complete; it's watched no more.
#[test]
fn a_message_flagged_while_written_is_flagged_in_sent_until_a_reply() {
    let (mut s, id) = account("follow-up-sent");
    let today = quatrelle_model::dates::today(&s.clock);
    let tomorrow = quatrelle_model::dates::day_string(today + 1);
    let mid = send(&mut s, &id, json!({"due": "tomorrow", "reminder": format!("{tomorrow}T10:00")}));
    assert!(!mid.is_empty() && s.compose.is_none(), "sent");
    let at = s.clock.utc((today + 1) * 86_400 + 10 * 3600);
    let on_disk = std::fs::read_to_string(s.store.as_ref().unwrap().root().join(REPLY_WATCHES)).unwrap();
    assert!(on_disk.contains(&mid), "{on_disk}");

    // Quatrelle opened again; its copy comes into Sent: flagged, due tomorrow, reminding at ten.
    let mut s = Session::open(s.store.clone(), quatrelle_model::dates::Clock::new(NOW, 0));
    folders(&mut s, &id, &[("INBOX", FolderRole::Inbox), ("Sent", FolderRole::Sent), ("Archive", FolderRole::Archive), ("Junk", FolderRole::Junk)]);
    s.take_jobs();
    assert_eq!(s.reply_watches.len(), 1, "read back");
    let copy = file_in(&mut s, mail(&id, "Sent", 1, "riley@studio.example", &mid, ""));
    let m = kept(&mut s, &copy);
    assert!(m.flags.flagged);
    assert_eq!((s.follow_up_due(&m), s.follow_up_reminder(&m)), (Some(today + 1), Some(at)));
    assert!(ops(&mut s).contains(&Op::SetFlag { keys: vec![copy.clone()], flag: Flag::Flagged, on: true, all: false }), "on the server too");
    assert!(s.undo.is_empty(), "Quatrelle flagged it: nothing to undo");

    // The user's own mail naming it (a note to self) isn't a reply.
    file_in(&mut s, mail(&id, "INBOX", 1, "Riley@Studio.example", "note@studio.example", &mid));
    // Sam's out-of-office answer isn't one either, nor what a list sends.
    let away = Summary { kind: MessageKind::AutoReply, ..mail(&id, "INBOX", 2, "sam@example.org", "away@example.org", &mid) };
    file_in(&mut s, away);
    file_in(&mut s, Summary { bulk: true, ..mail(&id, "INBOX", 3, "list@example.org", "list@example.org", &mid) });
    // Nor what comes into Junk.
    file_in(&mut s, mail(&id, "Junk", 1, "sam@example.org", "junk@example.org", &mid));
    // Nor a message about the same thing that doesn't answer it.
    file_in(&mut s, mail(&id, "INBOX", 4, "sam@example.org", "same-subject@example.org", ""));
    assert!(kept(&mut s, &copy).flags.flagged);
    assert_eq!(s.reply_watches.len(), 1);

    // Sam's reply, in the Archive (a rule filed it there): complete, done today.
    file_in(&mut s, mail(&id, "Archive", 1, "sam@example.org", "re@example.org", &mid));
    let m = kept(&mut s, &copy);
    assert!(!m.flags.flagged && m.flags.follow_up_complete(), "{:?}", m.flags);
    assert_eq!(s.follow_up_done(&m), Some(today));
    assert!(s.reply_watches.is_empty());
    let completed = ops(&mut s);
    assert!(completed.contains(&Op::SetFlag { keys: vec![copy.clone()], flag: Flag::Flagged, on: false, all: false }), "{completed:?}");
    assert!(s.undo.is_empty(), "the reply did it: nothing to undo");

    // Flagged again by hand, then another reply: left as it is (no longer watched).
    s.run("folder.open", &json!({"account": id, "folder": "Sent"})).unwrap();
    s.run("list.select", &json!({"key": copy.to_id()})).unwrap();
    s.run("mail.flag", &json!({"due": "nextWeek"})).unwrap();
    file_in(&mut s, mail(&id, "INBOX", 5, "ana@example.org", "re2@example.org", &mid));
    assert!(kept(&mut s, &copy).flags.flagged);
    done(s);
}

/// No follow-up: the copy isn't flagged. A reply that comes before the copy (or after the flag
/// was cleared) ends the watch, and nothing is flagged or completed. A copy that never comes is
/// let go two months on.
#[test]
fn only_mail_flagged_while_written_is_followed_up() {
    let (mut s, id) = account("follow-up-sent-not");
    let plain = send(&mut s, &id, json!(false));
    let copy = file_in(&mut s, mail(&id, "Sent", 1, "riley@studio.example", &plain, ""));
    assert!(!kept(&mut s, &copy).flags.flagged);
    assert!(s.reply_watches.is_empty());

    // Answered before its copy came: never flagged.
    let early = send(&mut s, &id, json!({"due": "none"}));
    file_in(&mut s, mail(&id, "INBOX", 1, "sam@example.org", "re@example.org", &early));
    assert!(s.reply_watches.is_empty());
    let copy = file_in(&mut s, mail(&id, "Sent", 2, "riley@studio.example", &early, ""));
    assert!(!kept(&mut s, &copy).flags.flagged);

    // Flag cleared by hand, then answered: neither flagged nor complete.
    let cleared = send(&mut s, &id, json!({"due": "today"}));
    let copy = file_in(&mut s, mail(&id, "Sent", 3, "riley@studio.example", &cleared, ""));
    assert!(kept(&mut s, &copy).flags.flagged);
    s.run("folder.open", &json!({"account": id, "folder": "Sent"})).unwrap();
    s.run("list.select", &json!({"key": copy.to_id()})).unwrap();
    s.run("mail.flag", &json!({"on": false})).unwrap();
    file_in(&mut s, mail(&id, "INBOX", 2, "sam@example.org", "re2@example.org", &cleared));
    let m = kept(&mut s, &copy);
    assert!(!m.flags.flagged && !m.flags.follow_up_complete(), "{:?}", m.flags);

    // Never filed: let go once two months have gone by.
    send(&mut s, &id, json!({"due": "tomorrow"}));
    assert_eq!(s.reply_watches.len(), 1);
    s.clock.now = NOW + 62 * 86_400;
    file_in(&mut s, mail(&id, "INBOX", 3, "ana@example.org", "other@example.org", ""));
    assert!(s.reply_watches.is_empty());
    done(s);
}

/// The sample mailbox files what's sent itself: the copy is flagged at once, and what the user
/// did before stays the one Undo takes back.
#[test]
fn the_samples_copy_is_flagged_as_its_sent() {
    let mut s = sample_session("follow-up-sent-sample");
    let k = key_of(&s, "Character turnarounds");
    s.run("list.select", &k).unwrap();
    s.run("mail.flag", &json!({"due": "today"})).unwrap();
    let undo = s.undo.len();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "sam@example.org", "subject": "Storyboard", "body": "Notes?", "followUp": {"due": "nextWeek"}})).unwrap();
    s.run("compose.send", &json!({})).unwrap();
    assert_eq!(s.undo.len(), undo, "not on Undo");
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    let m = s.list.iter().find(|m| m.subject == "Storyboard").cloned().unwrap();
    assert!(m.flags.flagged);
    assert_eq!(s.follow_up_due(&m), Some(quatrelle_model::dates::FollowUp::NextWeek.due(&s.clock)));
    assert!(s.reply_watches.iter().all(|w| w.flagged));
    done(s);
}

/// What `followUp` takes, and refuses before changing anything.
#[test]
fn compose_takes_a_follow_up() {
    let mut s = sample_session("follow-up-compose");
    s.run("mail.new", &json!({})).unwrap();
    let today = quatrelle_model::dates::today(&s.clock);
    s.run("compose.update", &json!({"followUp": {"due": "2026-12-24", "reminder": "2026-12-23"}})).unwrap();
    let f = s.compose.as_ref().and_then(|c| c.follow_up).unwrap();
    assert_eq!(f.due, Some(quatrelle_model::dates::days_from_civil(2026, 12, 24)));
    assert_eq!(f.reminder, Some(s.clock.utc(quatrelle_model::dates::days_from_civil(2026, 12, 23) * 86_400 + 8 * 3600)));
    s.run("compose.update", &json!({"followUp": {"due": "tomorrow"}})).unwrap();
    assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), Some(SentFollowUp { due: Some(today + 1), reminder: None }));
    s.run("compose.update", &json!({"followUp": {}})).unwrap();
    assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), Some(SentFollowUp::default()), "no date");
    for bad in [
        json!({"followUp": {"due": "soon"}}),
        json!({"followUp": "tomorrow"}),
        json!({"followUp": {"due": "0900-01-01"}}),
        json!({"followUp": {"reminder": "later"}, "subject": "x"}),
    ] {
        assert!(s.run("compose.update", &bad).is_err(), "{bad}");
    }
    assert!(s.compose.as_ref().unwrap().follow_up.is_some() && s.compose.as_ref().unwrap().subject.is_empty(), "refused whole");
    s.run("compose.update", &json!({"followUp": false})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().follow_up, None);
    done(s);
}

/// What's watched comes from the disk: what can't be one is left out as it's read, and a file
/// that can't be read is set aside, said, and never written over.
#[test]
fn the_watches_read_from_disk_are_sound() {
    let (s, id) = account("follow-up-sent-disk");
    let store = s.store.clone().unwrap();
    let path = store.root().join(REPLY_WATCHES);
    let read = json!([
        {"account": id, "messageId": "ok@x.example", "followUp": {"due": 20_800}, "since": NOW},
        {"account": id, "messageId": "<brackets@x.example>", "since": NOW},
        {"account": id, "messageId": "far@x.example", "followUp": {"due": i64::MAX}, "since": NOW},
        {"account": id, "messageId": "late@x.example", "followUp": {"reminder": i64::MIN}, "since": NOW},
        {"account": id, "messageId": "x".repeat(1200), "since": NOW},
        {"account": "", "messageId": "who@x.example", "since": NOW},
        {"account": id, "messageId": "  ", "since": NOW},
        {"account": id, "messageId": "ctl\u{7}@x.example", "since": NOW},
    ]);
    std::fs::write(&path, read.to_string()).unwrap();
    let s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    assert_eq!(s.reply_watches.iter().map(|w| w.message_id.as_str()).collect::<Vec<_>>(), ["ok@x.example"]);

    // Damaged: set aside, read as none; what's watched next is kept anew.
    std::fs::write(&path, b"[{\"account\": ").unwrap();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(s.reply_watches.is_empty());
    assert!(store.root().join(format!("{REPLY_WATCHES}.bad")).exists(), "set aside");
    folders(&mut s, &id, &[("INBOX", FolderRole::Inbox), ("Sent", FolderRole::Sent)]);
    s.take_jobs();
    let mid = send(&mut s, &id, json!({"due": "today"}));
    let kept: Vec<ReplyWatch> = serde_json::from_slice(&std::fs::read(&path).unwrap_or_default()).unwrap_or_default();
    assert_eq!(kept.iter().map(|w| w.message_id.clone()).collect::<Vec<_>>(), [mid]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the user's alone");
    }

    // Too long to be one: set aside as well, never read through.
    std::fs::write(&path, vec![b' '; 3 * 1024 * 1024]).unwrap();
    let s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(s.reply_watches.is_empty());
    done(s);
}

/// On Exchange the copy's flag, its day and its reminder are the server's, as Outlook sets them
/// on the sent item: they go there, and the reply marks it complete there too.
#[test]
fn on_exchange_the_sent_items_flag_is_the_servers() {
    let mut s = Session::open(Some(temp("follow-up-sent-ews")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    folders(&mut s, &id, &[("INBOX", FolderRole::Inbox), ("Sent Items", FolderRole::Sent)]);
    s.take_jobs();
    let today = quatrelle_model::dates::today(&s.clock);
    let tomorrow = quatrelle_model::dates::day_string(today + 1);
    let mid = send(&mut s, &id, json!({"due": "tomorrow", "reminder": format!("{tomorrow}T10:00")}));
    let copy = file_in(&mut s, mail(&id, "Sent Items", 1, "zoe@contoso.example", &mid, ""));
    let sent = ops(&mut s);
    let day = FieldChange::Set((today + 1) * 86_400);
    let at = s.clock.utc((today + 1) * 86_400 + 10 * 3600);
    for want in [
        Op::SetFlag { keys: vec![copy.clone()], flag: Flag::Flagged, on: true, all: false },
        Op::SetFollowUp { keys: vec![copy.clone()], start: Some(day), due: Some(day), reminder: Some(FieldChange::Set(at)), title: None },
    ] {
        assert!(sent.contains(&want), "{want:?} in {sent:?}");
    }
    assert!(s.prefs.follow_up_reminder.is_empty() && s.prefs.follow_up.is_empty(), "the server's alone");

    // Answered: marked complete on the server (its flag's text kept, as Exchange does it).
    file_in(&mut s, mail(&id, "INBOX", 1, "sam@example.org", "re@example.org", &mid));
    let completed = ops(&mut s);
    assert!(completed.contains(&Op::SetKeyword { keys: vec![copy], keyword: FOLLOW_UP_COMPLETE.into(), on: true, name: None }), "{completed:?}");
    assert!(s.reply_watches.is_empty());
    done(s);
}

/// A report or a receipt naming the message isn't a reply: a read receipt, a delivery report, a
/// report that it couldn't be delivered (the message never came: its follow-up must stay), a
/// recall. Exchange says so by the message's kind; on IMAP, a `multipart/report` whose header
/// alone came is known as one too. A meeting answer from Sam still is a reply.
#[test]
fn a_report_or_a_receipt_is_not_a_reply() {
    let (mut s, id) = account("follow-up-reports");
    let mid = send(&mut s, &id, json!({"due": "tomorrow"}));
    let copy = file_in(&mut s, mail(&id, "Sent", 1, "riley@studio.example", &mid, ""));
    assert!(kept(&mut s, &copy).flags.flagged);
    let kinds = [
        MessageKind::ReadReceipt,
        MessageKind::NotRead,
        MessageKind::NotDelivered,
        MessageKind::Delayed,
        MessageKind::Delivered,
        MessageKind::Recall,
        MessageKind::RecallDone,
        MessageKind::RecallFailed,
    ];
    for (uid, kind) in (1..).zip(kinds) {
        let report = Summary { kind, ..mail(&id, "INBOX", uid, "sam@example.org", &format!("report-{uid}@example.org"), &mid) };
        file_in(&mut s, report);
        assert!(kept(&mut s, &copy).flags.flagged, "{kind:?} isn't a reply");
        assert_eq!(s.reply_watches.len(), 1, "{kind:?}: still watched");
    }
    // On IMAP: the header of Sam's read receipt, without `Auto-Submitted`.
    let head = format!(
        "From: Sam <sam@example.org>\r\nTo: riley@studio.example\r\nSubject: Read: Budget\r\nMessage-ID: <mdn@example.org>\r\n\
         In-Reply-To: <{mid}>\r\nReferences: <{mid}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/report; report-type=disposition-notification; boundary=\"b\"\r\n\r\n"
    );
    let key = MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 7, uid: 20 };
    let mdn = quatrelle_mime::summary_from_header(head.as_bytes(), key, quatrelle_model::Flags::default(), 0, NOW);
    assert_eq!(mdn.in_reply_to, mid, "it names the message");
    file_in(&mut s, mdn);
    assert!(kept(&mut s, &copy).flags.flagged, "an IMAP read receipt isn't a reply");
    assert_eq!(s.reply_watches.len(), 1);
    // Sam accepts a meeting in answer: a reply.
    file_in(&mut s, Summary { kind: MessageKind::MeetingAccepted, ..mail(&id, "INBOX", 21, "sam@example.org", "yes@example.org", &mid) });
    assert!(kept(&mut s, &copy).flags.follow_up_complete());
    assert!(s.reply_watches.is_empty());
    done(s);
}
