// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message sent again, or made the start of a new one, as Outlook's Resend This
//! Message opens one. What a stranger's message could slip in is in `again/hostile.rs`.

use super::*;
use crate::{AgainAsk, Compose};
use quatrelle_model::Sensitivity;

mod hostile;
mod refused;

/// `raw` put in the sample's `folder` and opened; its key.
pub(in crate::tests::writing) fn put(s: &mut Session, folder: &str, uid: u32, raw: &[u8]) -> MessageKey {
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder("sample", folder).unwrap();
    st.validity = st.validity.max(1);
    let key = MessageKey { account: "sample".into(), folder: folder.into(), validity: st.validity, uid };
    st.messages.insert(0, quatrelle_mime::summary_from_full(raw, key.clone(), quatrelle_model::Flags::default(), 0, NOW - 3600));
    store.save_folder("sample", folder, &st).unwrap();
    store.write_body(&key, raw).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: folder.into() });
    s.run("folder.open", &json!({"account": "sample", "folder": folder})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    key
}

/// What a command asks first.
pub(super) fn asked(answer: &serde_json::Value) -> Vec<AgainAsk> {
    serde_json::from_value(answer.get("ask").cloned().unwrap_or_else(|| json!([]))).unwrap()
}

/// The message opened by `cmd`, gone ahead with.
pub(in crate::tests::writing) fn taken(s: &mut Session, cmd: &str) -> Compose {
    s.run(cmd, &json!({"confirmed": true})).unwrap();
    s.compose.clone().expect("being written")
}

/// The newest message in Sent, its source.
fn sent(s: &mut Session, subject: &str) -> (MessageKey, Vec<u8>) {
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    let key = s.list.iter().find(|m| m.subject == subject).map(|m| m.key.clone()).unwrap_or_else(|| panic!("{subject} in Sent"));
    let raw = s.store.as_ref().unwrap().read_body(&key).unwrap();
    (key, raw)
}

const MINE: &str = "From: Riley Chen <riley@studio.example>\r\nTo: Ana <ana@soundlab.example>, Kai <kai@studio.example>\r\n\
Cc: Zoe <zoe@example.org>\r\nBcc: Boss Person <boss@studio.example>\r\nReply-To: Desk <desk@studio.example>\r\n\
Subject: RE: Plans\r\nMessage-ID: <first@studio.example>\r\nIn-Reply-To: <asked@soundlab.example>\r\n\
References: <root@soundlab.example> <asked@soundlab.example>\r\nImportance: high\r\n\
Disposition-Notification-To: riley@studio.example\r\nDate: Tue, 01 Dec 2026 10:00:00 +0000\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"M\"\r\n\r\n--M\r\nContent-Type: multipart/related; boundary=\"R\"\r\n\r\n\
--R\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<html><body><p>The <b>plans</b> are here.</p><p><img src=\"cid:logo@studio.example\" width=\"40\"></p></body></html>\r\n\
--R\r\nContent-Type: image/png\r\nContent-ID: <logo@studio.example>\r\nContent-Disposition: inline; filename=\"logo.png\"\r\n\r\nPNGDATA\r\n--R--\r\n\
--M\r\nContent-Type: text/plain; charset=windows-1252\r\nContent-Disposition: attachment; filename=\"notes.txt\"\r\n\
Content-Transfer-Encoding: 8bit\r\n\r\nNotes\r\n--M--\r\n";

/// Sent again, one's own message opens as it was: the same people (Bcc too, when its copy has
/// it), subject, text with its look and picture, file, importance, receipt and reply-to, in its
/// conversation; under no line saying who wrote it, with no second signature, and nothing has gone.
#[test]
fn ones_own_message_opens_as_it_was() {
    let mut s = sample_session("again-own");
    let key = put(&mut s, "Sent", 9500, MINE.as_bytes());
    assert!(s.sent_by_me(&key));
    let answer = s.run("mail.resend", &json!({})).unwrap();
    assert!(asked(&answer).is_empty(), "nothing to ask: {answer}");
    let c = s.compose.clone().expect("being written");
    assert_eq!((c.to.as_str(), c.cc.as_str()), ("Ana <ana@soundlab.example>; Kai <kai@studio.example>; ", "Zoe <zoe@example.org>; "));
    assert!(c.bcc.contains("boss@studio.example") && c.show_cc, "{}", c.bcc);
    assert!(c.reply_to.contains("desk@studio.example") && c.show_reply_to, "{}", c.reply_to);
    assert_eq!((c.subject.as_str(), c.importance, c.read_receipt), ("RE: Plans", 1, true));
    assert_eq!(c.body.trim(), format!("The plans are here.\n\n{}", quatrelle_mime::rich::PICTURE), "{:?}", c.body);
    assert!(c.styles.style(5).bold && !c.styles.style(0).bold);
    assert!(c.quote.is_none() && !c.body.contains("From:"), "no line over it");
    assert_eq!(c.inline.iter().map(|p| p.cid.as_str()).collect::<Vec<_>>(), ["logo@studio.example"]);
    assert_eq!(c.attachments.len(), 1, "the picture in the text isn't a file too");
    assert_eq!((c.attachments[0].name.as_str(), c.attachments[0].mime.as_str()), ("notes.txt", "text/plain; charset=windows-1252"));
    assert_eq!(c.in_reply_to, "asked@soundlab.example", "in its conversation");
    // A new message: neither the first one's id, nor a copy of it to replace, nor a message to mark.
    assert!(c.saved_id.is_empty() && c.draft.is_none() && c.source.is_none() && c.mode.is_none() && c.send_after.is_none());
    assert!(c.untouched() && s.take_jobs().is_empty(), "left as it came there's nothing to keep, and nothing has gone");
    let before = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap().messages.len();
    s.run("compose.send", &json!({"checked": true})).unwrap();
    assert_eq!(s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap().messages.len(), before + 1);
    let st = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    let new = st.messages.iter().filter(|m| m.subject == "RE: Plans" && m.key != key).map(|m| m.key.clone()).next().unwrap();
    let raw = String::from_utf8(s.store.as_ref().unwrap().read_body(&new).unwrap()).unwrap();
    assert!(!raw.contains("<first@studio.example>") && raw.contains("Message-ID: "), "an id of its own");
    assert!(!raw.contains("Tue, 01 Dec 2026"), "a date of its own");
    assert!(raw.contains("Reply-To:") && raw.contains("Disposition-Notification-To:") && !raw.contains("boss@studio.example"), "{raw}");
    done(s);
}

/// Its sensitivity goes with one's own message, and its expiry while it is still to come; not those
/// of someone else's.
#[test]
fn a_confidential_message_stays_so_sent_again() {
    let mut s = sample_session("again-confidential");
    let (to_come, gone) = ("Mon, 01 Jan 2035 00:00:00 +0000", "Tue, 01 Dec 2020 00:00:00 +0000");
    for (uid, from, expires, expected) in [
        (9502, "riley@studio.example", to_come, (Sensitivity::Confidential, 2_051_222_400)),
        (9503, "riley@studio.example", gone, (Sensitivity::Confidential, 0)),
        (9504, "morgan@mill.example", to_come, (Sensitivity::Normal, 0)),
    ] {
        let raw = MINE
            .replace("riley@studio.example>\r\nTo:", &format!("{from}>\r\nTo:"))
            .replace("Importance: high", &format!("Sensitivity: Company-Confidential\r\nExpires: {expires}"));
        put(&mut s, "Sent", uid, raw.as_bytes());
        let c = taken(&mut s, "mail.resend");
        assert_eq!((c.options.sensitivity, c.options.expires), expected, "{uid}");
        s.run("compose.discard", &json!({})).unwrap();
    }
    done(s);
}

/// Made the start of a new message, one's own is out of its conversation.
#[test]
fn a_new_message_started_from_ones_own_is_out_of_its_conversation() {
    let mut s = sample_session("again-own-new");
    put(&mut s, "Sent", 9501, MINE.as_bytes());
    let answer = s.run("mail.editAsNew", &json!({})).unwrap();
    assert!(asked(&answer).is_empty());
    let c = s.compose.clone().unwrap();
    assert!(c.in_reply_to.is_empty() && c.references.is_empty());
    assert!(c.to.contains("ana@soundlab.example") && c.body.contains("plans"));
    done(s);
}

/// What Quatrelle writes comes back as it was written: lists, a pasted table that stays a table, a
/// signature in HTML that is that signature again (so another put in takes its place), and the
/// original under a reply, still under it. Sent again twice, nothing is added.
#[test]
fn what_quatrelle_wrote_comes_back_whole() {
    let mut s = sample_session("again-ours");
    let html = "<table><tr><td>LOGO</td><td><b>Riley Chen</b><br>Studio</td></tr></table>";
    s.run("account.setSignature", &json!({"account": "sample", "signature": "Riley Chen", "rawHtml": html})).unwrap();
    open_mill(&mut s);
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.pasteHtml", &json!({"at": 0, "html": "<p>Dates:</p><ul><li>one</li><li>two</li></ul><table><tr><td>Mon</td><td>9:00</td></tr><tr><td>Tue</td><td>10:00</td></tr></table>"}))
        .unwrap();
    let first = s.compose.clone().unwrap();
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let (key, raw) = sent(&mut s, "Re: Invoice");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.resend", &json!({})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.tables.len(), 1, "a table still: {}", c.body);
    assert!(c.body.contains("Mon\t9:00") && c.body.contains("one") && c.body.contains("two"), "{}", c.body);
    let q = c.quote.clone().expect("the original under it");
    assert!((0..q.cells()).any(|n| q.cell(n).is_some_and(|(t, _)| t.contains("A warning in red"))));
    assert!(!c.body.contains("A warning in red"), "not in the text too: {}", c.body);
    assert_eq!(c.signature_html.is_empty(), first.signature_html.is_empty(), "{:?}", c.signature_html);
    let signed = |c: &Compose| c.bodies().1.unwrap_or_default().matches("LOGO").count();
    assert_eq!((signed(&first), signed(&c)), (1, 1), "one signature");
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let st = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    let again = st.messages.iter().find(|m| m.subject == "Re: Invoice" && m.key != key).unwrap().key.clone();
    let raw2 = s.store.as_ref().unwrap().read_body(&again).unwrap();
    let text = |raw: &[u8]| quatrelle_mime::parse(raw).unwrap().text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(text(&raw), text(&raw2), "the same words, once each");
    done(s);
}

/// The account's signature in the text of a message sent again is known for it: another put in
/// takes its place.
#[test]
fn the_signature_of_a_message_sent_again_is_never_doubled() {
    let mut s = sample_session("again-signature");
    s.run("account.setSignature", &json!({"account": "sample", "signature": "Riley Chen\nThe Studio"})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    let body = format!("Hello Ana.{}", s.compose.as_ref().unwrap().body);
    s.run("compose.update", &json!({"to": "ana@soundlab.example", "subject": "Hello", "body": body})).unwrap();
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let (key, _) = sent(&mut s, "Hello");
    s.run("mail.resend", &json!({"key": key.to_id()})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body.matches("The Studio").count(), 1, "{}", c.body);
    assert!(c.body.starts_with("Hello Ana.") && !c.signature.is_empty(), "{:?}", c.signature);
    s.run("account.setSignature", &json!({"account": "sample", "signature": "R. C."})).unwrap();
    s.run("compose.insertSignature", &json!({})).unwrap();
    let body = s.compose.as_ref().unwrap().body.clone();
    assert!(body.contains("R. C.") && !body.contains("The Studio"), "in its place: {body}");
    done(s);
}

/// A message laid out in columns is kept as it came and changed where it stands, its picture with
/// it, no empty line over it as it goes; it comes back so from Drafts.
#[test]
fn a_message_in_columns_keeps_them() {
    let mut s = sample_session("again-columns");
    let mine = String::from_utf8_lossy(MILL)
        .replace("From: Morgan Lee <morgan@mill.example>", "From: riley@studio.example")
        .replace("To: riley@", "To: ana@");
    put(&mut s, "Sent", 9502, mine.as_bytes());
    s.run("mail.resend", &json!({})).unwrap();
    let c = s.compose.clone().unwrap();
    let q = c.quote.clone().expect("kept as it came");
    assert!(c.body.is_empty() && q.cells() >= 4, "{:?}", c.body);
    let (text, html, pictures) = c.bodies();
    let html = html.unwrap();
    assert!(html.starts_with("<div class=\"quatrelle-quote\">") && html.contains("<table width=\"640\""), "{html}");
    assert!(text.starts_with("We will share"), "{text}");
    assert_eq!(pictures.len(), 1);
    s.run("compose.saveDraft", &json!({})).unwrap();
    let saved = s.compose.as_ref().unwrap().saved_id.clone();
    assert!(!saved.is_empty() && !saved.contains("invoice-1"), "a draft of its own: {saved}");
    s.compose = None;
    let draft = super::draft_key(&mut s, "Invoice");
    s.run("draft.edit", &json!({"key": draft.to_id()})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.quote.is_some_and(|q| q.cells() >= 4) && c.body.trim().is_empty(), "{:?}", c.body);
    done(s);
}

/// The voting buttons one's own message offered (Exchange's, kept with its row) are offered again;
/// someone else's aren't taken.
#[test]
fn its_voting_buttons_come_with_it() {
    let mut s = sample_session("again-voting");
    let theirs = MINE.replace("From: Riley Chen <riley@studio.example>", "From: Zoe <zoe@example.org>");
    for (uid, raw, offered) in [(9508, MINE, "Approve;Reject"), (9509, theirs.as_str(), "")] {
        let key = put(&mut s, "Sent", uid, raw.as_bytes());
        let store = s.store.clone().unwrap();
        let mut st = store.load_folder("sample", "Sent").unwrap();
        for m in st.messages.iter_mut().filter(|m| m.key == key) {
            m.voting = vec!["Approve".into(), "Reject".into()];
        }
        store.save_folder("sample", "Sent", &st).unwrap();
        s.apply(Event::FolderChanged { account: "sample".into(), folder: "Sent".into() });
        assert_eq!(s.summary(&key).unwrap().voting.len(), 2);
        assert_eq!(taken(&mut s, "mail.resend").voting, offered);
        s.run("compose.discard", &json!({})).unwrap();
    }
    done(s);
}

/// Plain text goes as plain text again.
#[test]
fn a_plain_message_stays_plain() {
    let mut s = sample_session("again-plain");
    let raw = "From: riley@studio.example\r\nTo: ana@soundlab.example\r\nSubject: Hi\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nOne\r\n\r\n  - two\r\n";
    put(&mut s, "Sent", 9503, raw.as_bytes());
    s.run("mail.resend", &json!({})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!((c.body.trim_end(), c.html), ("One\n\n  - two", false));
    assert!(c.bodies().1.is_none());
    done(s);
}

/// Sent from a shared mailbox, or from another of the account's addresses, it goes from there
/// again; someone else's message in a shared mailbox starts one from that mailbox.
#[test]
fn it_goes_from_where_it_went() {
    let mut s = sample_session("again-from");
    let from = |who: &str| MINE.replace("From: Riley Chen <riley@studio.example>", &format!("From: {who}"));
    put(&mut s, "Sent", 9504, from("Bookings <bookings@studio.example>").as_bytes());
    // Not an address of the user's: someone else's message.
    let answer = s.run("mail.resend", &json!({})).unwrap();
    assert!(matches!(asked(&answer).as_slice(), [AgainAsk::NotYours { .. }]), "{answer}");
    assert!(s.compose.is_none(), "nothing opens before the answer");
    for a in s.accounts.iter_mut().filter(|a| a.config.id == "sample") {
        a.config.send_from = vec!["Bookings <bookings@studio.example>".into()];
    }
    s.run("mail.resend", &json!({})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().from, "Bookings <bookings@studio.example>");
    s.run("compose.discard", &json!({})).unwrap();
    // A shared mailbox's, in its Sent Items.
    for f in s.accounts.iter_mut().flat_map(|a| a.folders.iter_mut()).filter(|f| f.path == "Archive") {
        (f.mailbox, f.role) = (Some("support@studio.example".into()), FolderRole::Sent);
    }
    put(&mut s, "Archive", 9505, from("Support <support@studio.example>").as_bytes());
    assert!(asked(&s.run("mail.resend", &json!({})).unwrap()).is_empty());
    assert_eq!(s.compose.as_ref().unwrap().from, "support@studio.example");
    s.run("compose.discard", &json!({})).unwrap();
    put(&mut s, "Archive", 9506, from("Stranger <who@else.example>").as_bytes());
    let answer = s.run("mail.editAsNew", &json!({})).unwrap();
    assert!(
        matches!(asked(&answer).as_slice(), [AgainAsk::NotYours { author, from }] if author.contains("who@else.example") && from.contains("support@studio.example")),
        "{answer}"
    );
    assert_eq!(taken(&mut s, "mail.editAsNew").from, "support@studio.example");
    done(s);
}

/// A message file, or an email attached to another, opened apart: taken up from there, in a
/// window of its own, as anyone's: its From is whoever's wrote the file.
#[test]
fn a_message_opened_apart_is_taken_up() {
    let mut s = sample_session("again-apart");
    let p = quatrelle_mime::parse(MINE.as_bytes()).unwrap();
    let key = s.open_message_file(MINE.as_bytes(), p);
    assert!(!s.sent_by_me(&key));
    assert!(matches!(asked(&s.run("mail.resend", &json!({"key": key.to_id()})).unwrap()).as_slice(), [AgainAsk::NotYours { .. }]));
    s.run("mail.resend", &json!({"key": key.to_id(), "confirmed": true})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.window && c.account == "sample" && c.body.contains("plans") && c.attachments.len() == 1);
    done(s);
}

/// As new mail opens: in the reading pane, or in a window of its own as the preferences say. The
/// message being written before is kept.
#[test]
fn it_opens_as_new_mail_does() {
    let mut s = sample_session("again-window");
    put(&mut s, "Sent", 9507, MINE.as_bytes());
    s.prefs.new_mail_window = false;
    s.run("mail.new", &json!({"to": "zoe@example.org"})).unwrap();
    s.run("mail.resend", &json!({})).unwrap();
    assert!(!s.compose.as_ref().unwrap().window);
    assert!(s.composes.iter().any(|c| c.to.contains("zoe@example.org")), "the other one kept");
    s.prefs.new_mail_window = true;
    s.run("mail.resend", &json!({})).unwrap();
    assert!(s.compose.as_ref().unwrap().window);
    done(s);
}
