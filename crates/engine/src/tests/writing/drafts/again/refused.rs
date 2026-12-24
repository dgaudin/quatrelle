// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the messages not taken up again, each saying what to do instead.

use super::*;

/// The refusal of `cmd`, one of those the catalogs have; nothing opened.
fn refused(s: &mut Session, params: serde_json::Value) -> String {
    let before = s.compose.as_ref().map(|c| c.id);
    let e = s.run("mail.resend", &params).unwrap_err();
    assert!(matches!(e, crate::CmdError::Failed(_)), "said, not only logged: {e:?}");
    assert_eq!(s.compose.as_ref().map(|c| c.id), before, "nothing opens");
    let said = e.to_string();
    assert!(
        crate::AGAIN_REFUSALS.contains(&said.as_str())
            || [crate::STILL_COMING, crate::STILL_DOWNLOADING, crate::NOT_DOWNLOADED].contains(&said.as_str()),
        "{said}"
    );
    said
}

/// An invitation, one's own or received, a meeting called off, an answer, a counter-proposal: sent
/// again as mail, they'd bring answers no meeting hears of. A calendar file that is no invitation
/// goes as the file it is.
#[test]
fn a_meetings_message_is_refused() {
    let mut s = sample_session("again-meeting");
    let mail = |from: &str, method: &str| {
        let line = if method.is_empty() { String::new() } else { format!("METHOD:{method}\r\n") };
        let param = if method.is_empty() { String::new() } else { format!("; method={method}") };
        format!(
            "From: {from}\r\nTo: ana@soundlab.example\r\nSubject: Review\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"M\"\r\n\r\n\
--M\r\nContent-Type: text/plain\r\n\r\nSee you\r\n--M\r\nContent-Type: text/calendar{param}\r\nContent-Disposition: attachment; filename=\"review.ics\"\r\n\r\n\
BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//x//EN\r\n{line}BEGIN:VEVENT\r\nUID:r1\r\nDTSTAMP:20261201T090000Z\r\nDTSTART:20261210T090000Z\r\nDTEND:20261210T100000Z\r\n\
SUMMARY:Review\r\nORGANIZER:mailto:riley@studio.example\r\nATTENDEE;PARTSTAT=ACCEPTED:mailto:ana@soundlab.example\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n--M--\r\n"
        )
    };
    let mut uid = 9540;
    for from in ["riley@studio.example", "ana@soundlab.example"] {
        for method in ["REQUEST", "CANCEL", "REPLY", "COUNTER"] {
            uid += 1;
            put(&mut s, "Sent", uid, mail(from, method).as_bytes());
            assert!(refused(&mut s, json!({"confirmed": true})).contains("calendar"), "{from} {method}");
        }
    }
    // As the services send them: beside the text, or alone.
    let ics = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:r2\r\nDTSTART:20261210T090000Z\r\nORGANIZER:mailto:riley@studio.example\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let head = "From: riley@studio.example\r\nTo: ana@soundlab.example\r\nSubject: Review\r\nMIME-Version: 1.0\r\n";
    let beside = format!(
        "{head}Content-Type: multipart/alternative; boundary=\"A\"\r\n\r\n--A\r\nContent-Type: text/html\r\n\r\n<p>See you</p>\r\n--A\r\nContent-Type: text/calendar; method=REQUEST\r\n\r\n{ics}--A--\r\n"
    );
    let alone = format!("{head}Content-Type: text/calendar; method=REQUEST\r\n\r\n{ics}");
    for raw in [beside, alone] {
        uid += 1;
        put(&mut s, "Sent", uid, raw.as_bytes());
        assert!(refused(&mut s, json!({})).contains("calendar"), "{raw}");
    }
    for method in ["", "PUBLISH"] {
        uid += 1;
        put(&mut s, "Sent", uid, mail("riley@studio.example", method).as_bytes());
        s.run("mail.resend", &json!({})).unwrap();
        assert_eq!(s.compose.as_ref().unwrap().attachments.len(), 1, "{method}: a file");
        s.run("compose.discard", &json!({})).unwrap();
    }
    done(s);
}

/// A draft is carried on with, not sent again; one waiting in the Outbox is changed there.
#[test]
fn a_draft_and_the_outbox_say_where_to_go() {
    let mut s = sample_session("again-draft");
    put(&mut s, "Drafts", 9560, MINE.as_bytes());
    assert!(refused(&mut s, json!({})).contains("draft"));
    let (mut s2, id) = server_session("again-outbox");
    s2.run("mail.new", &json!({})).unwrap();
    s2.run("compose.update", &json!({"to": "ann@example.org", "subject": "Later", "body": "x", "sendAfter": NOW + 86_400})).unwrap();
    s2.run("compose.send", &json!({"checked": true})).unwrap();
    let key = MessageKey { account: id, folder: crate::session::OUTBOX.into(), validity: 0, uid: 1 };
    assert!(refused(&mut s2, json!({"key": key.to_id()})).contains("Outbox"));
    done(s2);
    done(s);
}

/// Not here yet, or not here at all: said so, and nothing opens with part of it.
#[test]
fn a_message_not_downloaded_is_not_taken_up_in_part() {
    let mut s = sample_session("again-missing");
    let key = put(&mut s, "Sent", 9561, MINE.as_bytes());
    s.store.as_ref().unwrap().remove_body(&key);
    assert_eq!(refused(&mut s, json!({})), crate::NOT_DOWNLOADED);
    // Its text alone, its files still coming.
    if let Some(r) = s.reading.as_mut() {
        r.text_first = true;
    }
    assert_eq!(refused(&mut s, json!({})), crate::STILL_COMING);
    // Nothing open, and no message named.
    s.reading = None;
    assert!(matches!(s.run("mail.resend", &json!({})), Err(crate::CmdError::Disabled(_))));
    assert!(matches!(s.run("mail.resend", &json!({"key": "junk"})), Err(crate::CmdError::Params(_))));
    done(s);
}

/// Too many files, a text past what a message's HTML is read to: refused before anything is made
/// of it, in the time one reading of the message takes.
#[test]
fn a_message_too_big_is_refused() {
    let mut s = sample_session("again-big");
    let head = "From: riley@studio.example\r\nTo: ana@soundlab.example\r\nSubject: Big\r\nMIME-Version: 1.0\r\n";
    let part = "--M\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"a.pdf\"\r\n\r\nx\r\n";
    let files = |n: usize| format!("{head}Content-Type: multipart/mixed; boundary=\"M\"\r\n\r\n{}--M--\r\n", part.repeat(n));
    put(&mut s, "Sent", 9562, files(crate::AGAIN_FILES_MAX + 1).as_bytes());
    assert!(refused(&mut s, json!({})).contains("too many files"));
    put(&mut s, "Sent", 9563, files(crate::AGAIN_FILES_MAX).as_bytes());
    s.run("mail.resend", &json!({})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().attachments.len(), crate::AGAIN_FILES_MAX);
    s.run("compose.discard", &json!({})).unwrap();
    for kind in ["plain", "html"] {
        let long = format!("{head}Content-Type: text/{kind}\r\n\r\n{}", "word ".repeat(quatrelle_mime::HTML_MAX / 5 + 10));
        put(&mut s, "Sent", if kind == "plain" { 9564 } else { 9565 }, long.as_bytes());
        assert!(refused(&mut s, json!({})).contains("too big"), "{kind}");
    }
    done(s);
}

/// Past the size a source is held at, it's refused unread, wherever it's kept.
#[test]
fn a_source_past_what_is_held_is_refused() {
    let mut s = sample_session("again-huge");
    let key = put(&mut s, "Sent", 9566, MINE.as_bytes());
    let mut raw = MINE.as_bytes().to_vec();
    raw.resize(crate::HELD_SOURCE_MAX + 1, b'\n');
    s.store.as_ref().unwrap().write_body(&key, &raw).unwrap();
    assert!(refused(&mut s, json!({"key": key.to_id()})).contains("too big"));
    done(s);
}

/// With no account that can send (only a data file open), it says to add one: nothing opens that
/// would take a signature it doesn't have once an account is there.
#[test]
fn with_no_account_to_send_from_it_says_so() {
    let mut s = sample_session("again-no-sender");
    let p = quatrelle_mime::parse(MINE.as_bytes()).unwrap();
    let key = s.open_message_file(MINE.as_bytes(), p);
    s.accounts.clear();
    assert!(refused(&mut s, json!({"key": key.to_id()})).contains("add one"));
    done(s);
}
