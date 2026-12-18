// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A meeting's calendar goes inline beside the text (RFC 6047 section 2.4), so Exchange takes it
//! as a meeting and not as a file.

use super::*;

const ICS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n";

fn from() -> EmailAddress {
    EmailAddress::new("Riley", "riley@example.com")
}

fn built(d: &Draft) -> String {
    String::from_utf8_lossy(&build(d, &from(), 1_700_000_000, "m@example.com").unwrap()).to_string()
}

fn invite(method: &str) -> Draft {
    Draft {
        to: vec![EmailAddress::new("Zoe", "zoe@example.org")],
        subject: "Meeting".into(),
        body: "See the calendar.".into(),
        calendar: Some(OutCalendar { method: method.into(), data: ICS.into() }),
        ..Default::default()
    }
}

/// The `Content-Type` lines of a built message, in order, unfolded.
fn types(text: &str) -> Vec<String> {
    let unfolded = text.replace("\r\n ", " ").replace("\r\n\t", " ");
    unfolded.lines().filter_map(|l| l.strip_prefix("Content-Type: ")).map(str::to_string).collect()
}

#[test]
fn a_meetings_calendar_goes_inline_beside_the_text() {
    let text = built(&invite("REQUEST"));
    let t = types(&text);
    assert!(t.first().is_some_and(|c| c.starts_with("multipart/alternative")), "{text}");
    assert_eq!(t.len(), 3, "{text}");
    assert!(t[1].starts_with("text/plain"), "{text}");
    assert_eq!(t[2], "text/calendar; charset=\"utf-8\"; method=\"REQUEST\"", "{text}");
    assert!(!text.contains("Content-Disposition") && !text.contains("invite.ics"), "{text}");
    // The reader finds the calendar in it, as one part, and no other file.
    let p = parse(text.as_bytes()).unwrap();
    assert_eq!(p.attachments.iter().map(|a| a.mime.as_str()).collect::<Vec<_>>(), ["text/calendar"], "{:?}", p.attachments);
    assert_eq!(attachment_data(text.as_bytes(), 0).map(|d| String::from_utf8_lossy(&d).replace("\r\n", "\n")), Some(ICS.replace("\r\n", "\n")));
    assert!(text.contains("METHOD:REQUEST"), "{text}");
}

#[test]
fn with_files_the_alternative_sits_in_mixed() {
    let mut d = invite("REQUEST");
    d.attachments = vec![OutAttachment { name: "agenda.pdf".into(), mime: "application/pdf".into(), data: b"%PDF".to_vec(), ..Default::default() }];
    let text = built(&d);
    let t = types(&text);
    assert!(t.first().is_some_and(|c| c.starts_with("multipart/mixed")), "{text}");
    assert!(t.get(1).is_some_and(|c| c.starts_with("multipart/alternative")), "{text}");
    assert!(t.iter().any(|c| c.starts_with("text/calendar")) && t.iter().any(|c| c.starts_with("application/pdf")), "{text}");
    assert!(!text.contains("invite.ics"), "{text}");
}

#[test]
fn with_html_the_calendar_is_the_last_alternative() {
    let mut d = invite("CANCEL");
    d.html = Some("<p>See the calendar.</p>".into());
    let text = built(&d);
    let t = types(&text);
    assert!(t.first().is_some_and(|c| c.starts_with("multipart/alternative")), "{text}");
    let kinds: Vec<&str> = t.iter().skip(1).map(|c| c.split(';').next().unwrap_or_default()).collect();
    assert_eq!(kinds, ["text/plain", "text/html", "text/calendar"], "{text}");
    assert!(t.last().is_some_and(|c| c.contains("method=\"CANCEL\"")), "{text}");
}

#[test]
fn a_method_is_cut_to_a_token() {
    let text = built(&invite("REQ\r\nX: y"));
    assert!(text.contains("method=\"REQXY\""), "{text}");
    assert!(!text.contains("\r\nX: y"), "{text}");
    let long = built(&invite(&"a".repeat(200)));
    let want = format!("method=\"{}\"", "A".repeat(64));
    assert!(long.contains(&want), "{long}");
    assert!(!long.contains(&format!("{}A", "A".repeat(64))), "{long}");
}
