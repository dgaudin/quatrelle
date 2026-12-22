// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Who sends a meeting's invitations and answers on a calendar server that could send them itself
//! (RFC 6638): said to the server only, never in an invitation or a file.

use super::*;

/// A meeting as a server keeps it: Quatrelle sends its messages (`SCHEDULE-AGENT` on the
/// organizer), the server says what it did for one guest (`SCHEDULE-STATUS`), and the copy is a
/// guest's own.
const SCHEDULED: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:s1\r\nDTSTART:20261110T100000Z\r\nDTEND:20261110T110000Z\r\n\
    ORGANIZER;CN=Ann;SCHEDULE-AGENT=\"client\":mailto:ann@x.example\r\n\
    ATTENDEE;PARTSTAT=NEEDS-ACTION;SCHEDULE-STATUS=\"3.7,1.2\":mailto:bob@x.example\r\n\
    X-QUATRELLE-GUEST-COPY:TRUE\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// The event of a calendar with these lines in its `VEVENT`.
fn with(lines: &str) -> CalEvent {
    let text = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:w\r\nDTSTART:20261110T100000Z\r\n{lines}END:VEVENT\r\nEND:VCALENDAR\r\n");
    parse(&text, 0).events.remove(0)
}

/// Read from the organizer (any case, quoted or not); written on the organizer and on every
/// guest in a server's copy (SOGo reads the organizer's, Stalwart, Nextcloud and Cyrus the
/// guests'), never in an invitation (RFC 6638 §7.1) or a file.
#[test]
fn schedule_agent_is_written_for_a_server_only() {
    let e = parse(SCHEDULED, 0).events.remove(0);
    assert!(e.client_scheduled);
    let server = write_for_server(std::slice::from_ref(&e), 0).replace("\r\n ", "");
    assert!(server.contains("ORGANIZER;CN=\"Ann\";SCHEDULE-AGENT=CLIENT:mailto:ann@x.example"), "{server}");
    assert!(server.contains("ATTENDEE;PARTSTAT=NEEDS-ACTION;SCHEDULE-AGENT=CLIENT:mailto:bob@x.example"), "{server}");
    assert!(!server.contains("SCHEDULE-STATUS"), "the server's own word is never written: {server}");
    for method in [Some("REQUEST"), Some("REPLY"), Some("CANCEL"), Some("COUNTER"), None] {
        let plain = write(std::slice::from_ref(&e), method, 0);
        assert!(!plain.contains("SCHEDULE-"), "{method:?}: {plain}");
    }
    assert!(parse(&server, 0).events.remove(0).client_scheduled, "read back from the server's copy");
    // Not said: a meeting the server sends, or one that says so on a guest alone.
    for organizer in [
        "ORGANIZER;SCHEDULE-AGENT=SERVER:mailto:a@x.example",
        "ORGANIZER;SCHEDULE-AGENT=NONE:mailto:a@x.example",
        "ORGANIZER;SCHEDULE-AGENT=CLIENTS:mailto:a@x.example",
        "ORGANIZER;X-SCHEDULE-AGENT=CLIENT:mailto:a@x.example",
        "ORGANIZER:mailto:a@x.example",
    ] {
        let e = with(&format!("{organizer}\r\nATTENDEE;SCHEDULE-AGENT=CLIENT:mailto:b@x.example\r\n"));
        assert!(!e.client_scheduled, "{organizer}");
        let server = write_for_server(std::slice::from_ref(&e), 0);
        assert!(!server.contains("SCHEDULE-AGENT"), "{organizer}: {server}");
    }
    // A stranger's invitation can't say it: an iTIP message never carries it.
    let invitation = SCHEDULED.replace("BEGIN:VEVENT", "METHOD:REQUEST\r\nBEGIN:VEVENT");
    let came = parse(&invitation, 0).events.remove(0);
    assert!(!came.client_scheduled && !came.server_delivered, "{came:?}");
}

/// `SCHEDULE-STATUS` 1.x (pending) or 2.x (delivered) on a guest: the server delivered this
/// version itself (RFC 6638 §3.2.9); any other code, or one that isn't a code, says nothing.
/// Only read, never written.
#[test]
fn schedule_status_2_says_the_server_delivered() {
    assert!(parse(SCHEDULED, 0).events.remove(0).server_delivered, "1.2 among the codes");
    let many_bad = vec!["9.9"; 100_000].join(",");
    let many_then_good = format!("{many_bad},2.0");
    for (status, delivered) in [
        ("2.0", true),
        ("1.1", true),
        ("2.8.1", true),
        ("\"5.1, 2.0\"", true),
        (many_then_good.as_str(), true),
        ("3.7", false),
        ("5.1", false),
        ("", false),
        ("2", false),
        ("2.", false),
        (".2", false),
        ("2.x", false),
        ("2x.0", false),
        ("20", false),
        ("2.0.0.0", false),
        ("-2.0", false),
        ("\u{ff12}.0", false),
        ("2.0é", false),
        (many_bad.as_str(), false),
    ] {
        let e = with(&format!("ORGANIZER:mailto:a@x.example\r\nATTENDEE;SCHEDULE-STATUS={status}:mailto:b@x.example\r\n"));
        assert_eq!(e.server_delivered, delivered, "{:?}", status.get(..40).unwrap_or(status));
        let server = write_for_server(std::slice::from_ref(&e), 0);
        assert!(!server.contains("SCHEDULE-STATUS"), "{server}");
        assert!(!parse(&server, 0).events.remove(0).server_delivered, "never written, so never read back");
    }
    // On the organizer's line, it's the answer's delivery, not the invitations'.
    assert!(!with("ORGANIZER;SCHEDULE-STATUS=2.0:mailto:a@x.example\r\nATTENDEE:mailto:b@x.example\r\n").server_delivered);
}

/// The mark of a guest's own copy is put once, at the start of the lines kept (never inside one
/// of their components), goes to a server with the copy and is read back from it; it never
/// leaves in an invitation, an answer or a file, however it's written, and a stranger's
/// invitation that carries it is no copy of the user's.
#[test]
fn the_guest_copy_mark_never_leaves_in_an_invitation() {
    let mut e = with(
        "ORGANIZER:mailto:zoe@x.example\r\nATTENDEE;PARTSTAT=ACCEPTED:mailto:me@x.example\r\nX-OTHER:1\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\nACTION:DISPLAY\r\nEND:VALARM\r\n",
    );
    assert!(!is_guest_copy(&e));
    mark_guest_copy(&mut e);
    mark_guest_copy(&mut e);
    assert!(is_guest_copy(&e));
    assert_eq!(e.extra.iter().filter(|l| l.starts_with(GUEST_COPY)).count(), 1, "marked once: {:?}", e.extra);
    assert_eq!(e.extra.first().map(String::as_str), Some("X-QUATRELLE-GUEST-COPY:TRUE"), "{:?}", e.extra);
    let server = write_for_server(std::slice::from_ref(&e), 0);
    assert!(server.contains("\r\nX-QUATRELLE-GUEST-COPY:TRUE\r\n"), "{server}");
    assert!(is_guest_copy(&parse(&server, 0).events.remove(0)), "read back from the server's copy");
    // Written another way by another computer: the mark all the same, and never sent.
    let odd = with("x-quatrelle-guest-copy;X-A=1:true\r\nX-QUATRELLE-GUEST-COPYING:no\r\n");
    assert!(is_guest_copy(&odd));
    assert!(!is_guest_copy(&with("X-QUATRELLE-GUEST-COPYING:no\r\n")), "only the name itself");
    for copy in [&e, &odd] {
        for method in [Some("REQUEST"), Some("REPLY"), Some("CANCEL"), Some("COUNTER"), None] {
            let plain = write(std::slice::from_ref(copy), method, 0).to_ascii_uppercase();
            assert!(!plain.contains("X-QUATRELLE-GUEST-COPY:") && !plain.contains("X-QUATRELLE-GUEST-COPY;"), "{method:?}: {plain}");
        }
    }
    // An invitation that came with it: not the user's copy.
    let invitation = format!("METHOD:REQUEST\r\n{}", server.trim_start_matches("BEGIN:VCALENDAR\r\n"));
    let came = parse(&format!("BEGIN:VCALENDAR\r\n{invitation}"), 0).events.remove(0);
    assert!(!is_guest_copy(&came), "{:?}", came.extra);
}

/// An answer's words go in its `COMMENT`, whatever they hold: separators, line breaks, text
/// looking like more iCalendar, a line past 75 octets. They read back as typed, add no property
/// and no component, and take the place of the organizer's own comment; an alarm's stays.
#[test]
fn an_answers_words_go_in_its_comment_alone() {
    let mut e = CalEvent { uid: "mtg-1".into(), summary: "Mix".into(), start: 0, end: 3600, ..Default::default() };
    e.extra = ["COMMENT;LANGUAGE=en:Theirs", "BEGIN:X-PART", "comment:Kept", "END:X-PART", "Comment:Theirs too"].map(String::from).to_vec();
    let words = format!("a,b;c\\n\nEND:VEVENT\r\nATTENDEE:mailto:eve@example.org\n{}", "é🎧".repeat(60));
    set_comment(&mut e, &words);
    assert_eq!(e.extra.len(), 4, "{:?}", e.extra);
    let ics = write(std::slice::from_ref(&e), Some("REPLY"), 0);
    assert!(ics.lines().all(|l| l.len() <= 75), "{ics}");
    assert_eq!(ics.lines().filter(|l| l.starts_with("END:VEVENT") || l.starts_with("ATTENDEE")).count(), 1, "{ics}");
    let unfolded = ics.replace("\r\n ", "");
    let mine: Vec<&str> = unfolded.lines().filter(|l| l.starts_with("COMMENT")).collect();
    let [mine] = mine[..] else { panic!("{ics}") };
    assert_eq!(unescape(mine.strip_prefix("COMMENT:").unwrap()), words.replace("\r\n", "\n"));
    set_comment(&mut e, "");
    assert_eq!(e.extra, ["BEGIN:X-PART", "comment:Kept", "END:X-PART"]);
}
