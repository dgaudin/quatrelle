// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a reply in the reading pane set aside for another message, and the copies kept
//! in Drafts.

use super::*;

/// Whether the list marks the message `subject` as having a reply waiting (`[Draft]`).
fn marked(s: &Session, subject: &str) -> bool {
    s.list.iter().find(|m| m.subject == subject).is_some_and(|m| s.has_draft_reply(m))
}

fn drafts(s: &mut Session) -> Vec<String> {
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let subjects = s.list.iter().map(|m| m.subject.clone()).collect();
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    subjects
}

/// As Outlook's reply in the reading pane: reading another message sets it aside — kept in
/// Drafts — and that message shows; back on the first, the reply comes back as it was left.
/// Discard takes its copy out of Drafts too.
#[test]
fn a_reply_in_the_reading_pane_is_set_aside_for_another_message() {
    let mut s = sample_session("set-aside");
    let poster = key_of(&s, "Your proof for the festival poster is ready");
    let mix = key_of(&s, "Sound mix, version 3");
    s.run("list.open", &poster).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.update", &json!({"body": "Approved!\n"})).unwrap();
    // The message replied to, read again: the reply stays.
    s.run("list.open", &poster).unwrap();
    assert!(s.compose.is_some());
    s.run("list.open", &mix).unwrap();
    assert!(s.compose.is_none(), "the pane shows the message chosen");
    assert_eq!(s.reading.as_ref().map(|r| r.key.to_id()).as_deref(), mix["key"].as_str());
    assert_eq!(s.set_aside.len(), 1);
    assert!(s.notices.last().is_some_and(|n| n.text == "Draft saved"));
    assert!(marked(&s, "Your proof for the festival poster is ready"), "its message is marked [Draft]");
    assert!(!marked(&s, "Sound mix, version 3"));
    assert!(drafts(&mut s).contains(&"Re: Your proof for the festival poster is ready".to_string()), "kept in Drafts");
    s.run("list.open", &poster).unwrap();
    let c = s.compose.clone().expect("the reply comes back");
    assert!(c.body.starts_with("Approved!") && !c.window, "{:?}", c.body);
    assert!(s.set_aside.is_empty());
    // Another folder sets it aside too.
    s.run("folder.open", &json!({"account": "sample", "folder": "Archive"})).unwrap();
    assert!(s.compose.is_none() && s.set_aside.len() == 1);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.run("list.open", &poster).unwrap();
    assert!(s.compose.is_some());
    s.run("compose.discard", &json!({})).unwrap();
    assert!(s.compose.is_none());
    assert!(!drafts(&mut s).iter().any(|d| d.starts_with("Re: Your proof")), "discarded with its copy in Drafts");
    assert!(!marked(&s, "Your proof for the festival poster is ready"), "and no longer marked");
    // A reply left as it came simply goes.
    s.run("list.open", &poster).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    s.run("list.open", &mix).unwrap();
    assert!(s.compose.is_none() && s.set_aside.is_empty());
    assert!(drafts(&mut s).is_empty(), "nothing kept");
    done(s);
}

/// A draft from Drafts is carried on (Quatrelle closed meanwhile, or the reply's message gone):
/// sent, its copy goes.
#[test]
fn a_draft_from_drafts_is_carried_on_and_goes_once_sent() {
    let mut s = sample_session("edit-draft");
    let poster = key_of(&s, "Your proof for the festival poster is ready");
    s.run("list.open", &poster).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.update", &json!({"body": "Approved, *thanks*!\n"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    // Kept in Drafts (Quatrelle closed meanwhile): the message is marked all the same.
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    assert!(marked(&s, "Your proof for the festival poster is ready"));
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let draft = key_of(&s, "Re: Your proof for the festival poster is ready");
    s.run("draft.edit", &draft).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.to, "Print Shop <orders@printshop.example>; ");
    assert!(c.body.starts_with("Approved,") && !c.saved_id.is_empty());
    // Taken up and left as it was saved: nothing to ask about when it's closed; changed, there is.
    assert!(!s.compose_written(), "as it was saved");
    s.run("compose.update", &json!({"body": "Approved, *thanks*! Printing Monday.\n"})).unwrap();
    assert!(s.compose_written(), "changed since");
    s.run("compose.update", &json!({"body": c.body.clone()})).unwrap();
    assert_eq!(c.source.as_ref().map(|k| k.to_id()).as_deref(), poster["key"].as_str(), "the message it answers, found by its Message-ID");
    s.run("compose.send", &json!({})).unwrap();
    assert!(s.compose.is_none());
    assert!(drafts(&mut s).is_empty(), "sent: the draft goes");
    let original = s.list.iter().find(|m| m.subject == "Your proof for the festival poster is ready").unwrap();
    assert!(original.flags.answered && !s.has_draft_reply(original), "marked Replied, and no longer [Draft]");
    done(s);
}

/// A server account's copy is numbered by the server once it's listed: found in Drafts by its
/// `Message-ID`, it's replaced at the next save and goes when the message is discarded (it used
/// to stay there for good).
#[test]
fn a_server_accounts_draft_is_found_by_its_message_id() {
    let store = temp("server-draft");
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let f = |p: &str, role| quatrelle_model::Folder { account: id.clone(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![f("INBOX", FolderRole::Inbox), f("Drafts", FolderRole::Drafts)] });
    s.take_jobs();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@soundlab.example", "subject": "Plans"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::SaveDraft { replaces: None, .. }]));
    let mid = s.compose.as_ref().unwrap().saved_id.clone();
    assert!(!mid.is_empty());
    // The server lists the copy.
    let listed = |s: &mut Session, uid: u32| {
        let key = MessageKey { account: id.clone(), folder: "Drafts".into(), validity: 1, uid };
        let m = Summary { key: key.clone(), message_id: mid.clone(), subject: "Plans".into(), ..Default::default() };
        let st = quatrelle_store::FolderState { validity: 1, uid_next: uid + 1, messages: vec![m], ..Default::default() };
        s.store.as_ref().unwrap().save_folder(&id, "Drafts", &st).unwrap();
        s.apply(Event::FolderChanged { account: id.clone(), folder: "Drafts".into() });
        key
    };
    let first = listed(&mut s, 7);
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::SaveDraft { replaces: Some(k), .. }] if *k == first), "saved again in its place");
    assert_eq!(s.compose.as_ref().unwrap().saved_id, mid, "under the same Message-ID");
    let second = listed(&mut s, 8);
    // Saved again before the server listed the last save: the copy listed is replaced, the one
    // more goes. Quatrelle's own tidying, not the user's deleting (Exchange purges it).
    let more = MessageKey { uid: 9, ..second.clone() };
    let mut st = s.store.as_ref().unwrap().load_folder(&id, "Drafts").unwrap();
    st.messages.push(Summary { key: more.clone(), message_id: mid.clone(), subject: "Plans".into(), ..Default::default() });
    s.store.as_ref().unwrap().save_folder(&id, "Drafts", &st).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Drafts".into() });
    s.run("compose.saveDraft", &json!({})).unwrap();
    let jobs = s.take_jobs();
    assert!(
        matches!(jobs.as_slice(), [Job::Apply { op: Op::Expunge { keys, tidy: true }, .. }, Job::SaveDraft { replaces: Some(_), .. }] if keys.len() == 1),
        "the copy more goes as tidying: {jobs:?}"
    );
    let second = listed(&mut s, 10);
    s.run("compose.discard", &json!({})).unwrap();
    let jobs = s.take_jobs();
    assert!(
        matches!(jobs.as_slice(), [Job::Apply { op: Op::Expunge { keys, tidy: true }, .. }] if *keys == vec![second]),
        "discarded: its copy goes, as tidying: {jobs:?}"
    );
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

/// A save's copy not listed yet replaces nothing (#327), but only for a minute: on a server
/// whose Drafts is read again as changes (no `FolderChanged`), every later save replaced
/// nothing, and each one left a copy more.
#[test]
fn a_draft_not_listed_for_a_minute_replaces_its_copies_again() {
    let store = temp("server-draft-unlisted");
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let f = |p: &str, role| quatrelle_model::Folder { account: id.clone(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![f("INBOX", FolderRole::Inbox), f("Drafts", FolderRole::Drafts)] });
    s.take_jobs();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@soundlab.example", "subject": "Plans"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::SaveDraft { replaces: None, .. }]));
    let mid = s.compose.as_ref().unwrap().saved_id.clone();
    // The copy comes in Drafts' list as a change (the list isn't read anew).
    let key = MessageKey { account: id.clone(), folder: "Drafts".into(), validity: 1, uid: 7 };
    let m = Summary { key: key.clone(), message_id: mid.clone(), subject: "Plans".into(), ..Default::default() };
    let st = quatrelle_store::FolderState { validity: 1, uid_next: 8, messages: vec![m], ..Default::default() };
    // Told as its account's thread tells a sync's changes.
    let store = s.store.clone().unwrap();
    let noting = store.note_changes(&id, "Drafts");
    store.save_folder(&id, "Drafts", &st).unwrap();
    match noting.take() {
        quatrelle_store::Noted::Changed(change) => s.apply(Event::FolderSynced { account: id.clone(), folder: "Drafts".into(), change }),
        other => panic!("not told: {other:?}"),
    }
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::SaveDraft { replaces: None, .. }]), "saved again at once: nothing replaced");
    later(&mut s, 61);
    s.take_jobs();
    s.run("compose.saveDraft", &json!({})).unwrap();
    let jobs = s.take_jobs();
    assert!(matches!(jobs.as_slice(), [Job::SaveDraft { replaces: Some(k), .. }] if *k == key), "a minute on, its copy is replaced: {jobs:?}");
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

/// A server account that lists no Drafts (GreenMail, a new account on many hosts) refused every
/// draft ("this account has no Drafts folder"), so a message being written was lost as Quatrelle
/// closed. Its draft goes to `Drafts`, which the connection makes there.
#[test]
fn a_draft_on_a_server_without_drafts_is_kept() {
    let store = temp("no-drafts");
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let inbox =
        quatrelle_model::Folder { account: id.clone(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox] });
    s.take_jobs();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@soundlab.example", "subject": "Plans", "body": "To finish"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::SaveDraft { folder, .. }] if folder == "Drafts"));
    // As Quatrelle closes: kept on this computer, for Drafts at the next connection.
    assert_eq!(s.keep_drafts(), 1);
    assert!(matches!(s.take_jobs().as_slice(), [Job::KeepDraft { folder, .. }] if folder == "Drafts"));
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

/// A made-up message laid out in nested tables, as business mail writes a signature: an icon
/// column beside the numbers, a coloured warning, a logo cell; with a style sheet, a script, a
/// handler and a tracking picture to leave out.
pub(super) const MILL: &[u8] = b"From: Morgan Lee <morgan@mill.example>\r\nTo: riley@studio.example\r\nSubject: Invoice\r\n\
Message-ID: <invoice-1@mill.example>\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/related; boundary=\"R\"\r\n\r\n--R\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<html><head><style>.warn{color:#ff0000}</style><script>alert(1)</script></head><body>\
<p>We will share the updated invoice soon.</p>\
<table width=\"640\"><tr><td width=\"40\"><img src=\"cid:phone@mill.example\" width=\"16\" alt=\"phone\"></td>\
<td width=\"420\"><table><tr><td>+00 1234 5678</td></tr><tr><td><b class=\"warn\" onclick=\"steal()\">A warning in red</b></td></tr></table></td>\
<td width=\"180\" align=\"right\">Mill</td></tr></table>\
<img src=\"https://tracker.example/open.gif\" width=\"1\" height=\"1\"></body></html>\r\n\
--R\r\nContent-Type: image/png\r\nContent-ID: <phone@mill.example>\r\nContent-Disposition: inline; filename=\"phone.png\"\r\n\r\nPNGDATA\r\n--R--\r\n";

/// [`MILL`] in the sample Inbox, opened in the reading pane; its key.
pub(super) fn open_mill(s: &mut Session) -> MessageKey {
    open_in_inbox(s, MILL, 9400)
}

/// Message `raw`, put in the sample Inbox as number `uid`, opened in the reading pane; its key.
pub(super) fn open_in_inbox(s: &mut Session, raw: &[u8], uid: u32) -> MessageKey {
    let store = s.store.clone().unwrap();
    let mut inbox = store.load_folder("sample", "INBOX").unwrap();
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: inbox.validity, uid };
    inbox.messages.insert(0, quatrelle_mime::summary_from_full(raw, key.clone(), quatrelle_model::Flags::default(), 0, NOW - 3600));
    store.save_folder("sample", "INBOX", &inbox).unwrap();
    store.write_body(&key, raw).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    key
}

/// The draft in Drafts with `subject`.
fn draft_key(s: &mut Session, subject: &str) -> MessageKey {
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    s.list.iter().find(|m| m.subject == subject).map(|m| m.key.clone()).unwrap_or_else(|| panic!("{subject} in Drafts"))
}

/// As Outlook opens a draft from Drafts: as it was saved. A reply comes back with its
/// recipients (Bcc too), importance and read receipt, its text and formatting, the line over the
/// original, its picture in place (it came back as a file, beside a broken picture), and the
/// message it answers; a forward, with the message it forwards (it had none). Saved again it
/// replaces its copy; sent, it leaves Drafts and marks the original replied to, and what's sent
/// carries neither the Bcc nor what it answers.
#[test]
fn a_draft_opens_again_as_it_was_saved() {
    let mut s = sample_session("draft-reopen");
    let mill = open_mill(&mut s);
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.update", &json!({"bcc": "boss@studio.example", "importance": "high", "readReceipt": true})).unwrap();
    {
        let c = s.compose.as_mut().unwrap();
        c.styles.fit(&c.body);
        let typed = quatrelle_mime::rich::Styles::plain("All paid.");
        quatrelle_mime::rich::splice(&mut c.body, &mut c.styles, 0..0, "All paid.", &typed);
        c.styles.restyle(&c.body, 4..8, |st| quatrelle_mime::rich::Style { bold: true, ..st.clone() });
    }
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    let key = draft_key(&mut s, "Re: Invoice");
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    let c = s.compose.clone().expect("being written again");
    assert_eq!(c.draft.as_ref(), Some(&key), "its copy, to replace");
    assert!(c.to.contains("morgan@mill.example") && c.bcc.contains("boss@studio.example") && c.show_cc, "{} / {}", c.to, c.bcc);
    assert_eq!((c.subject.as_str(), c.importance, c.read_receipt), ("Re: Invoice", 1, true));
    assert!(c.body.starts_with("All paid.") && c.styles.style(5).bold && !c.styles.style(0).bold, "{}", c.body);
    let rule = c.body.split('\n').position(|l| l.starts_with("From: ")).and_then(|l| l.checked_sub(1)).map(|l| c.styles.para(l).rule);
    assert_eq!(rule, Some(true), "the line over the original: {}", c.body);
    assert!(
        c.inline.iter().any(|p| p.cid == "phone@mill.example"),
        "its picture in place: {:?}",
        c.inline.iter().map(|p| &p.cid).collect::<Vec<_>>()
    );
    assert!(c.attachments.is_empty(), "not a file: {:?}", c.attachments.iter().map(|a| &a.name).collect::<Vec<_>>());
    assert!(c.bodies().1.unwrap_or_default().contains("cid:phone@mill.example") && c.bodies().2.len() == 1);
    assert_eq!((c.source.as_ref(), c.mode), (Some(&mill), Some(quatrelle_mime::ReplyMode::Reply)), "the message it answers");
    // Opened again while it's being written: the same one.
    s.run("compose.popOut", &json!({})).unwrap_or_default();
    assert_eq!(s.run("draft.edit", &json!({"key": key.to_id()})).unwrap()["compose"], json!(c.id));
    // Saved again: one copy in Drafts.
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    assert_eq!(s.list.iter().filter(|m| m.subject == "Re: Invoice").count(), 1, "replaced, not added");
    s.run("compose.send", &json!({"checked": true})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    assert!(!s.list.iter().any(|m| m.subject == "Re: Invoice"), "gone from Drafts once sent");
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    assert!(s.list.iter().find(|m| m.key == mill).is_some_and(|m| m.flags.answered), "the original replied to");
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    let sent = s.list.iter().find(|m| m.subject == "Re: Invoice").map(|m| m.key.clone()).expect("sent");
    let raw = String::from_utf8_lossy(&s.store.as_ref().unwrap().read_body(&sent).unwrap()).to_string();
    assert!(!raw.contains("boss@studio.example") && !raw.contains(quatrelle_mime::SOURCE_HEADER), "{raw}");
    // A forward's draft comes back a forward of the same message.
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": mill.to_id()})).unwrap();
    s.run("mail.forward", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    let key = draft_key(&mut s, "Fwd: Invoice");
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    let c = s.compose.as_ref().unwrap();
    assert_eq!((c.source.as_ref(), c.mode), (Some(&mill), Some(quatrelle_mime::ReplyMode::Forward)));
    assert!(s.run("draft.edit", &json!({"key": "nonsense"})).is_err());
    done(s);
}

/// Only a draft is edited: a message received (in the Inbox, not marked a draft) is never read as
/// one, as its headers would be taken for what the user saved (links, send options, the message
/// it answers). A draft is, from Drafts.
#[test]
fn only_a_draft_is_edited() {
    let mut s = sample_session("only-drafts-edited");
    let poster = key_of(&s, "Your proof for the festival poster is ready");
    let err = s.run("draft.edit", &poster).unwrap_err();
    assert!(matches!(err, CmdError::Disabled(_)), "{err}");
    assert!(s.compose.is_none(), "nothing opened");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Kept"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    let key = draft_key(&mut s, "Kept");
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    assert!(s.compose.is_some());
    done(s);
}

/// Upstream issue #52: a forward begun and left in Drafts marks its message `[Draft]` as a reply
/// does (the forward names the message only in its own copy), and sent, it no longer does.
#[test]
fn a_forward_left_in_drafts_marks_its_message() {
    let mut s = sample_session("forward-marks");
    let poster = key_of(&s, "Your proof for the festival poster is ready");
    let subject = "Your proof for the festival poster is ready";
    assert!(!marked(&s, subject));
    s.run("list.open", &poster).unwrap();
    s.run("mail.forward", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    assert!(marked(&s, subject), "the forwarded message carries the mark");
    assert!(!marked(&s, "Sound mix, version 3"));
    // Carried on and discarded: the mark goes.
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let draft = key_of(&s, "Fwd: Your proof for the festival poster is ready");
    s.run("draft.edit", &draft).unwrap();
    s.run("compose.discard", &json!({})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    assert!(!marked(&s, subject), "discarded: no longer marked");
    done(s);
}

/// A draft kept in plain text comes back from its server with an HTML part the server made of it
/// (gromox: a `<pre>` holding the same text): taken up again, it's that text, in the usual font —
/// not the `<pre>`, which wrote it all in a fixed-width one.
#[test]
fn a_draft_the_server_gave_a_pre_of_its_text_comes_back_as_text() {
    let mut s = sample_session("draft-server-pre");
    let text = "Texte du brouillon, repris ensuite.";
    let raw = format!(
        "From: Riley Moreno <riley@studio.example>\r\nTo: ann@x.example\r\nSubject: Kept plain\r\nMessage-ID: <kept-plain@studio.example>\r\n\
         MIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"b\"\r\n\r\n\
         --b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n\
         --b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><head><meta name=\"Generator\" content=\"gromox-texttohtml\"></head>\
         <body><pre>{text}</pre></body></html>\r\n--b--\r\n"
    );
    let store = s.store.clone().unwrap();
    let mut drafts = store.load_folder("sample", "Drafts").unwrap();
    drafts.validity = drafts.validity.max(1);
    let key = MessageKey { account: "sample".into(), folder: "Drafts".into(), validity: drafts.validity, uid: 9500 };
    let flags = quatrelle_model::Flags { draft: true, seen: true, ..Default::default() };
    drafts.messages.insert(0, quatrelle_mime::summary_from_full(raw.as_bytes(), key.clone(), flags, 0, NOW - 60));
    store.save_folder("sample", "Drafts", &drafts).unwrap();
    store.write_body(&key, raw.as_bytes()).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "Drafts".into() });
    assert_eq!(draft_key(&mut s, "Kept plain"), key);
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    let c = s.compose.clone().expect("being written again");
    assert_eq!(c.body.trim_end(), text);
    assert!(c.body.char_indices().all(|(i, _)| !c.styles.style(i).mono), "not in a fixed-width font");
    done(s);
}

/// A signature written in HTML comes back from Drafts as it went in: where it stood, the same
/// HTML, its picture with it once (it came back as text, the HTML lost).
#[test]
fn a_draft_keeps_its_html_signature() {
    let mut s = sample_session("draft-html-signature");
    let png = crate::sample::sample_png();
    let code = "<table><tr><td><img src=\"cid:photo@sig\" width=\"80\"></td><td><b>Riley Moreno</b><br>Producer</td></tr></table>";
    s.run("account.setSignature", &json!({"account": "sample", "signature": "Riley Moreno\nProducer", "rawHtml": code})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    {
        let c = s.compose.as_mut().unwrap();
        c.inline.push(quatrelle_mime::InlinePicture { cid: "photo@sig".into(), name: "photo.png".into(), mime: "image/png".into(), data: png });
    }
    let written = s.compose.clone().unwrap();
    assert!(written.body.contains(quatrelle_mime::rich::SIGNATURE), "the HTML signature stands in the text: {:?}", written.body);
    let body = format!("Hello Ann,{}", written.body);
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Card draft", "body": body})).unwrap();
    let before = s.compose.as_ref().unwrap().bodies().1.unwrap_or_default();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    let key = draft_key(&mut s, "Card draft");
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.body.starts_with("Hello Ann,") && c.body.contains(quatrelle_mime::rich::SIGNATURE), "{:?}", c.body);
    assert_eq!(c.signature_html.matches("<table").count(), 1, "the same HTML: {}", c.signature_html);
    let (_, html, pictures) = c.bodies();
    let html = html.unwrap_or_default();
    assert_eq!(html.matches("<table").count(), before.matches("<table").count(), "{html}");
    assert_eq!(html.matches("cid:photo@sig").count(), 1, "its photo once: {html}");
    assert_eq!(pictures.iter().filter(|p| p.cid == "photo@sig").count(), 1);
    done(s);
}

/// A draft keeps what reads whole in To: a name with a comma in it (`"Park, Zoe"`, as a reply
/// writes it) stays one recipient, not cut at the comma, and two addresses pasted with only a space
/// between them are two, not the first taken for the second's name.
#[test]
fn a_draft_keeps_every_whole_address_and_a_name_with_a_comma() {
    let mut s = sample_session("draft-whole-addresses");
    s.run("mail.new", &json!({})).unwrap();
    let to = "\"Park, Zoe\" <z@x.example>, Ann <a@b.example> Bob <c@d.example>, half@";
    s.run("compose.update", &json!({"to": to, "subject": "Whole"})).unwrap();
    assert_eq!(s.run("compose.close", &json!({})).unwrap()["saved"], true);
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let m = s.list.iter().find(|m| m.subject == "Whole").unwrap();
    let to: Vec<(&str, &str)> = m.to.iter().map(|a| (a.name.as_str(), a.email.as_str())).collect();
    assert_eq!(to, [("Park, Zoe", "z@x.example"), ("Ann", "a@b.example"), ("Bob", "c@d.example")]);
    // A quote left open (`6"`) hides the next address from the reading of the whole text; it
    // is kept all the same, being whole.
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "Jo 6\" Doe <jo@x.example>; bob@y.example", "subject": "Open quote"})).unwrap();
    assert_eq!(s.run("compose.close", &json!({})).unwrap()["saved"], true);
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let m = s.list.iter().find(|m| m.subject == "Open quote").unwrap();
    assert!(m.to.iter().any(|a| a.email == "bob@y.example"), "{:?}", m.to);
    done(s);
}

/// The clock `secs` on, and the session's per-frame work done.
fn later(s: &mut Session, secs: i64) {
    s.clock.now += secs;
    s.tick();
}

/// The drafts kept in the sample account's Drafts.
fn drafts_kept(s: &Session) -> usize {
    s.store.as_ref().unwrap().load_folder("sample", "Drafts").unwrap().messages.len()
}

/// What the session has said.
fn said(s: &Session) -> Vec<String> {
    s.notices.iter().map(|n| n.text.clone()).collect()
}

/// How many times a save on its own that couldn't keep the draft has been said.
fn failure_notices(s: &Session) -> usize {
    s.notices.iter().filter(|n| n.text.contains("couldn't be saved in Drafts")).count()
}

/// A server account with INBOX and Drafts, as the fake gives them.
fn server_session(name: &str) -> (Session, String) {
    let store = temp(name);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let f = |p: &str, role| quatrelle_model::Folder { account: id.clone(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![f("INBOX", FolderRole::Inbox), f("Drafts", FolderRole::Drafts)] });
    s.take_jobs();
    (s, id)
}

/// On this computer: saved every three minutes (Outlook's default) while it changed since, the
/// copy before replaced, nothing said but when it was saved; not when nothing changed, never
/// with the setting off, and at once in step with the setting shortened (issue #327).
#[test]
fn a_message_being_written_is_saved_on_its_own_every_few_minutes() {
    let mut s = sample_session("autosave-local");
    assert_eq!(s.prefs.save_drafts_minutes, 3, "on, every 3 minutes, as Outlook's");
    let before = drafts_kept(&s);
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@soundlab.example", "subject": "Plans", "body": "First"})).unwrap();
    s.tick();
    later(&mut s, 179);
    assert_eq!(drafts_kept(&s), before, "not yet");
    later(&mut s, 1);
    assert_eq!(drafts_kept(&s), before + 1, "saved after three minutes");
    let first = s.compose.as_ref().and_then(|c| c.draft.clone()).expect("its copy");
    assert_eq!(s.compose.as_ref().and_then(|c| c.saved_at), Some(NOW + 180), "when, for the message to say");
    assert!(!said(&s).iter().any(|n| n == "Draft saved"), "quietly: {:?}", said(&s));
    // Nothing changed since: nothing saved.
    later(&mut s, 180);
    assert_eq!(s.compose.as_ref().and_then(|c| c.draft.clone()), Some(first.clone()), "not saved again");
    assert_eq!(drafts_kept(&s), before + 1);
    // Changed: saved again, in the place of the copy before.
    s.run("compose.update", &json!({"body": "First, then second"})).unwrap();
    later(&mut s, 180);
    let second = s.compose.as_ref().and_then(|c| c.draft.clone()).unwrap();
    assert_ne!(second, first);
    assert_eq!(drafts_kept(&s), before + 1, "replaced, not added");
    assert_eq!(s.compose.as_ref().and_then(|c| c.saved_at), Some(NOW + 540));
    // Off: never.
    s.run("options.saveDrafts", &json!({"minutes": 0})).unwrap();
    s.run("compose.update", &json!({"body": "Third"})).unwrap();
    later(&mut s, 3600);
    assert_eq!(s.compose.as_ref().and_then(|c| c.draft.clone()), Some(second.clone()), "off");
    // Every ten minutes, then every minute: a minute on, it's saved.
    s.run("options.saveDrafts", &json!({"minutes": 10})).unwrap();
    later(&mut s, 1);
    s.run("options.saveDrafts", &json!({"minutes": 1})).unwrap();
    later(&mut s, 1);
    assert_eq!(s.compose.as_ref().and_then(|c| c.draft.clone()), Some(second.clone()), "a minute isn't up yet");
    later(&mut s, 60);
    assert_ne!(s.compose.as_ref().and_then(|c| c.draft.clone()), Some(second), "saved a minute on");
    assert!(matches!(s.run("options.saveDrafts", &json!({"minutes": 100})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("options.saveDrafts", &json!({"minutes": -1})), Err(CmdError::Params(_))));
    s.run("compose.discard", &json!({})).unwrap();

    // A reply as Quatrelle made it, nothing written in it: not saved.
    let kept = drafts_kept(&s);
    let k = key_of(&s, "Your proof for the festival poster is ready");
    s.run("list.open", &k).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    later(&mut s, 120);
    later(&mut s, 120);
    assert_eq!(drafts_kept(&s), kept, "nothing written: nothing saved");
    assert!(s.compose.as_ref().is_some_and(|c| c.saved_at.is_none()));
    done(s);
}

/// On a server: saved there quietly (no notice of the save, nor of where it went when the
/// server couldn't be reached); never while a save of it is still on its way, so it stays one
/// draft; a failure said once (issue #327).
#[test]
fn a_message_saved_on_its_own_on_a_server_stays_one_draft_and_says_little() {
    let (mut s, id) = server_session("autosave-server");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@example.org", "subject": "Plans", "body": "One"})).unwrap();
    s.tick();
    later(&mut s, 180);
    let first = s.compose.as_ref().unwrap().saved_id.clone();
    assert!(!first.is_empty());
    assert_eq!(s.compose.as_ref().and_then(|c| c.saved_at), Some(NOW + 180));
    // Changed while that save is on its way: not saved again until it's done.
    s.run("compose.update", &json!({"body": "One two"})).unwrap();
    later(&mut s, 180);
    let jobs = s.take_jobs();
    assert!(matches!(jobs.as_slice(), [Job::SaveDraft { replaces: None, .. }]), "one save at a time: {jobs:?}");
    // The save ended, the draft kept on this computer: nothing said, the message says when.
    s.apply(Event::DraftNotice {
        account: id.clone(),
        message: "the draft is kept on this computer; it goes to Drafts when you're back online".into(),
    });
    assert!(said(&s).is_empty(), "nothing said: {:?}", said(&s));
    // Its next look saves what changed, as the same draft (none of it listed on the server).
    later(&mut s, 180);
    let jobs = s.take_jobs();
    assert!(
        matches!(jobs.as_slice(), [Job::SaveDraft { raw, replaces: None, .. }] if String::from_utf8_lossy(raw).contains(&format!("Message-ID: <{first}>"))),
        "the same draft, replacing nothing while unlisted: {jobs:?}"
    );
    assert_eq!(s.compose.as_ref().unwrap().saved_id, first);
    // Save draft is said, and so is where the draft went.
    s.run("compose.update", &json!({"body": "One two three"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::SaveDraft { .. }]));
    s.apply(Event::DraftNotice {
        account: id.clone(),
        message: "the draft is kept on this computer; it goes to Drafts when you're back online".into(),
    });
    assert_eq!(said(&s), ["Draft saved", "zoe@example.org: the draft is kept on this computer; it goes to Drafts when you're back online"]);
    s.notices.clear();

    // Kept nowhere: said, once. A save the server keeps (its Drafts read again): a failure after
    // that is said again.
    let cid = s.compose.as_ref().unwrap().id;
    s.compose.as_mut().unwrap().account = "gone".into();
    assert!(s.save_compose_draft(cid, true).is_err());
    assert!(s.save_compose_draft(cid, true).is_err());
    assert_eq!(failure_notices(&s), 1, "once: {:?}", said(&s));
    s.compose.as_mut().unwrap().account = id.clone();
    s.run("compose.update", &json!({"body": "Five"})).unwrap();
    s.save_compose_draft(cid, true).unwrap();
    assert_eq!(failure_notices(&s), 1, "handed to the server, not kept yet");
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Drafts".into() });
    s.compose.as_mut().unwrap().account = "gone".into();
    assert!(s.save_compose_draft(cid, true).is_err());
    assert_eq!(failure_notices(&s), 2, "said again after a save kept it: {:?}", said(&s));

    // Being sent: not saved on its own.
    s.take_jobs();
    s.compose.as_mut().unwrap().account = id.clone();
    s.run("compose.update", &json!({"body": "Six"})).unwrap();
    s.compose.as_mut().unwrap().sending = true;
    later(&mut s, 180);
    later(&mut s, 180);
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::SaveDraft { .. } | Job::KeepDraft { .. })), "nothing being sent is saved");
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

/// A message set aside says where its draft went, though a save on its own before kept that
/// quiet (#327): the account stayed among the quiet ones.
#[test]
fn a_draft_set_aside_after_a_quiet_save_says_where_it_went() {
    let (mut s, id) = server_session("aside-after-quiet");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@example.org", "subject": "Plans", "body": "One"})).unwrap();
    s.tick();
    later(&mut s, 180);
    assert!(matches!(s.take_jobs().as_slice(), [Job::SaveDraft { .. }]), "saved on its own");
    let notice = "the draft is kept on this computer; it goes to Drafts when you're back online";
    s.apply(Event::DraftNotice { account: id.clone(), message: notice.into() });
    assert!(said(&s).is_empty());
    s.run("compose.update", &json!({"body": "One two"})).unwrap();
    // Written in the reading pane, as a reply is: another message opened sets it aside.
    if let Some(c) = s.compose.as_mut() {
        c.window = false;
    }
    s.set_compose_aside(None);
    s.apply(Event::DraftNotice { account: id.clone(), message: notice.into() });
    assert_eq!(said(&s), vec!["Draft saved".to_string(), format!("zoe@example.org: {notice}")]);
}

/// A message sent, or discarded, while a save of its own was still on its way (behind a long
/// sync, or kept on this computer while offline): its copy comes into Drafts after the message
/// is done with, and goes then. It stayed: opened again and sent, the message went twice. Kept in
/// mind through a restart (a draft kept offline is filed at the next connection).
#[test]
fn a_draft_saved_on_its_own_goes_when_it_comes_after_the_message_is_done() {
    let (mut s, id) = server_session("draft-after-sent");
    // Its copy listed in Drafts, as the server numbers it.
    let listed = |s: &mut Session, uid: u32, mid: &str| {
        let key = MessageKey { account: id.clone(), folder: "Drafts".into(), validity: 1, uid };
        let mut st = s.store.as_ref().unwrap().load_folder(&id, "Drafts").unwrap_or_default();
        st.validity = 1;
        st.uid_next = uid + 1;
        st.messages.push(Summary { key: key.clone(), message_id: mid.into(), subject: "Plans".into(), ..Default::default() });
        s.store.as_ref().unwrap().save_folder(&id, "Drafts", &st).unwrap();
        s.apply(Event::FolderChanged { account: id.clone(), folder: "Drafts".into() });
        key
    };
    // The copies the session takes out, taken out of the cache on disk as the pool does, which
    // then says the folder changed.
    let expunged = |s: &mut Session| -> Vec<MessageKey> {
        let keys: Vec<MessageKey> = s
            .take_jobs()
            .iter()
            .filter_map(|j| if let Job::Apply { op: Op::Expunge { keys, .. }, .. } = j { Some(keys.clone()) } else { None })
            .flatten()
            .collect();
        if !keys.is_empty() {
            let store = s.store.clone().unwrap();
            let mut st = store.load_folder(&id, "Drafts").unwrap_or_default();
            st.messages.retain(|m| !keys.contains(&m.key));
            store.save_folder(&id, "Drafts", &st).unwrap();
            s.apply(Event::FolderChanged { account: id.clone(), folder: "Drafts".into() });
        }
        keys
    };
    let write = |s: &mut Session, body: &str| -> (u64, String) {
        s.run("mail.new", &json!({})).unwrap();
        s.run("compose.update", &json!({"to": "ann@example.org", "subject": "Plans", "body": body})).unwrap();
        s.tick();
        later(s, 180);
        assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SaveDraft { .. })), "saved on its own");
        let c = s.compose.as_ref().unwrap();
        (c.id, c.saved_id.clone())
    };
    // Sent on the second connection before the save, behind the sync, is done.
    let (cid, sent) = write(&mut s, "One");
    s.run("compose.send", &json!({})).unwrap();
    s.take_jobs();
    s.apply(Event::Sent { account: id.clone(), id: cid });
    assert!(expunged(&mut s).is_empty(), "nothing in Drafts yet");
    let late = listed(&mut s, 7, &sent);
    assert_eq!(expunged(&mut s), [late], "the copy saved after the message went goes");
    // Discarded the same way.
    let (_, discarded) = write(&mut s, "Two");
    s.run("compose.discard", &json!({})).unwrap();
    s.take_jobs();
    let late = listed(&mut s, 8, &discarded);
    assert_eq!(expunged(&mut s), [late], "the copy of a message discarded goes");
    // Sent offline (into the Outbox), Quatrelle closed, the draft kept here filed at the next
    // connection: it goes too.
    let (cid, queued) = write(&mut s, "Three");
    s.run("compose.send", &json!({})).unwrap();
    s.take_jobs();
    s.apply(Event::Queued { account: id.clone(), id: cid, error: "offline".into() });
    let store = s.store.clone().unwrap();
    drop(s);
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW + 3600, 0));
    // Connected again: its folders, then the draft kept here filed and listed.
    let f = |p: &str, role| quatrelle_model::Folder { account: id.clone(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![f("INBOX", FolderRole::Inbox), f("Drafts", FolderRole::Drafts)] });
    s.take_jobs();
    let late = listed(&mut s, 9, &queued);
    assert_eq!(expunged(&mut s), [late], "the copy filed after a restart goes");
    // A draft still being written, its copy listed: it stays.
    let (_, writing) = write(&mut s, "Four");
    listed(&mut s, 10, &writing);
    assert!(expunged(&mut s).is_empty(), "a draft being written keeps its copy");
    let _ = std::fs::remove_dir_all(store.root());
}

/// Upstream #323: a draft opened again from Drafts keeps the fonts and sizes it was written in —
/// the message's own size, and a word's own typeface and size — and goes out in them again, the
/// message's own typeface not written again on every word. The fork already reads a saved
/// message's HTML through `html_to_rich`/`from_rich`, which keep them (proven here); upstream
/// needed `written_rich`/`from_written` because its `html_to_rich` strips sizes and typefaces.
#[test]
fn a_draft_opened_again_keeps_its_fonts() {
    let mut s = sample_session("draft-fonts");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@studio.example", "subject": "Fonts kept", "body": "Hello Anna"})).unwrap();
    {
        let c = s.compose.as_mut().unwrap();
        c.size = Some(14);
        c.styles.restyle(&c.body, 6..10, |st| quatrelle_mime::rich::Style { font: Some("Courier New".into()), size: Some(18), ..st.clone() });
    }
    let (_, written, _) = s.compose.clone().unwrap().bodies();
    let written = written.unwrap_or_default();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    let key = draft_key(&mut s, "Fonts kept");
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    let c = s.compose.clone().expect("being written again");
    assert_eq!(c.body, "Hello Anna");
    let at = |i: usize| c.styles.style(i);
    assert_eq!(at(0).size, Some(14), "the message's own size: {written:?}");
    assert_eq!((at(7).font.as_deref(), at(7).size), (Some("Courier New"), Some(18)), "a word's own: {written:?}");
    let (_, again, _) = c.bodies();
    let again = again.unwrap_or_default();
    assert!(again.contains("14pt") && again.contains("font-family:'Courier New',sans-serif; font-size:18pt"), "{again}");
    assert_eq!(again.matches("font-family:'").count(), 1, "the message's own typeface isn't written on every word: {again}");
    s.run("compose.discard", &json!({})).unwrap();

    // With a table in it: the text after the table too (it's read apart from what's before).
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@studio.example", "subject": "Prices kept", "body": "Prices below"})).unwrap();
    s.compose.as_mut().unwrap().size = Some(14);
    s.run("compose.pasteHtml", &json!({"html": "<table><tr><td>Paper</td><td>12.50</td></tr><tr><td>Ink</td><td>8.00</td></tr></table>"})).unwrap();
    let n = s.compose.as_ref().unwrap().body.chars().count();
    s.run("compose.pasteHtml", &json!({"html": "<p>Thanks</p>", "at": n})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    let key = draft_key(&mut s, "Prices kept");
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    let c = s.compose.clone().expect("being written again");
    let last = c.body.chars().count() - 1;
    assert!(c.body.ends_with("Thanks"), "{:?}", c.body);
    assert_eq!(c.styles.style(0).size, Some(14), "before the table");
    assert_eq!(c.styles.style(last).size, Some(14), "after the table: {:?}", c.body);
    let _ = std::fs::remove_dir_all(s.store.clone().unwrap().root());
}

pub(super) mod again;
mod autosave;
mod sealed;
mod tidying;
