// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The replies' dialog's own pieces: what dates it starts with, what it takes in from a server.

use super::*;
use quatrelle_engine::model::zone::Zone;

/// 2026-12-04 10:20 UTC: 11:20 in Paris.
fn paris() -> Clock {
    Clock::new(1_796_379_600 + 20 * 60, 3600).in_zone(Zone::named("Europe/Paris"))
}

fn form(v: &Vacation, rich: bool) -> Box<VacationForm> {
    match Dialog::vacation("a", v, true, rich, &paris()) {
        Dialog::Vacation(f) => f,
        _ => panic!("a replies dialog"),
    }
}

/// Dates ticked with none set start as Outlook starts them: the next whole hour today until the
/// same hour tomorrow.
#[test]
fn dates_ticked_now_start_at_the_next_whole_hour_for_a_day() {
    let mut f = form(&Vacation::default(), true);
    assert!(!f.dated && f.from.is_empty());
    f.prefill();
    assert_eq!((f.from.as_str(), f.from_time.as_str(), f.until.as_str(), f.until_time.as_str()), ("2026-12-04", "12:00", "2026-12-05", "12:00"));
}

/// The last hour of a day starts the next one.
#[test]
fn the_next_whole_hour_can_be_tomorrows_midnight() {
    let mut f = form(&Vacation::default(), true);
    f.clock = Clock::new(1796423400, 3600).in_zone(Zone::named("Europe/Paris"));
    f.prefill();
    assert_eq!((f.from.as_str(), f.from_time.as_str(), f.until.as_str()), ("2026-12-05", "00:00", "2026-12-06"));
}

/// The moments are shown as the local days and times they fall on (the end's day too), a time that
/// isn't on the half hour kept.
#[test]
fn moments_show_as_local_days_and_times() {
    let v = Vacation {
        enabled: true,
        text: "Away".into(),
        from: Some("2026-12-05".into()),
        until: Some("2026-12-06".into()),
        starts: Some("2026-12-05T15:00:00Z".into()),
        ends: Some("2026-12-06T16:15:00Z".into()),
        ..Default::default()
    };
    let f = form(&v, true);
    assert_eq!((f.from.as_str(), f.from_time.as_str(), f.until.as_str(), f.until_time.as_str()), ("2026-12-05", "16:00", "2026-12-06", "17:15"));
    // Where the server keeps plain text (Sieve), the times are shown and sent all the same.
    let f = form(&v, false);
    assert_eq!((f.from.as_str(), f.from_time.as_str(), f.params()["fromTime"].as_str()), ("2026-12-05", "16:00", Some("16:00")));
}

/// The server's HTML is read as the text it shows, formatting kept; too long, or with nothing in
/// it, it's the words; pictures and scripts aren't taken in.
#[test]
fn a_servers_html_is_read_with_its_look_and_without_pictures() {
    let (text, styles) = imported(Some("<p><b>Away</b> <img src=\"cid:x\"> until <IMG src=http://x.example/p.png>Monday</p>"), "words");
    assert_eq!(text.trim(), "Away until Monday");
    assert!(!styles.is_plain() && !text.contains(PICTURE));
    let long = format!("<p>{}</p>", "a".repeat(MAX_REPLY_HTML));
    assert_eq!(imported(Some(&long), "words").0, "words");
    assert_eq!(imported(Some("   "), "words").0, "words");
    assert_eq!(imported(None, "words").0, "words");
    for junk in ["<<<>>>", "<p", "<img", "<b><i></b></i>", "&#xD800;&#99999999;", "<script>x</script>"] {
        let _ = imported(Some(junk), "words");
    }
    assert_eq!(without_pictures("a<img src=x>b<IMG\nsrc=y>c<img"), "abc");
    assert_eq!(without_pictures("é<img src=\"é\">é"), "éé");
}

/// What goes out: the words with no markers, the HTML with no picture, each reply's own.
#[test]
fn the_replies_go_as_words_and_html() {
    let v = Vacation {
        enabled: true,
        text: "**Away** until Monday".into(),
        html: Some("<div><b>Away</b> until Monday</div>".into()),
        external: Some("Out".into()),
        external_html: Some("<div><i>Out</i></div>".into()),
        ..Default::default()
    };
    let f = form(&v, true);
    let p = f.params();
    assert_eq!(p["text"], "Away until Monday");
    assert!(p["html"].as_str().is_some_and(|h| h.contains("<b>Away</b>") && !h.contains("<img")), "{p}");
    assert_eq!(p["external"], "Out");
    assert!(p["externalHtml"].as_str().is_some_and(|h| h.contains("<i>Out</i>")), "{p}");
    // No reply of its own for outside: none sent.
    let mut f = f;
    f.split = false;
    let p = f.params();
    assert!(p.get("external").is_none() && p.get("externalHtml").is_none());
}

/// A reply left as it was goes back as the server has it, whatever the editor can't show (a
/// table, a typeface); changed, it goes as the editor has it; one the server keeps as plain words
/// sends no HTML until it's given a look.
#[test]
fn a_reply_left_as_it_was_goes_back_as_the_server_has_it() {
    let outlook = "<html><body><p style=\"font-family:Calibri\">Bonjour, <b>Away</b></p><table><tr><td>Desk</td></tr></table></body></html>";
    let v = Vacation { enabled: true, text: "Bonjour, **Away**\nDesk".into(), html: Some(outlook.into()), ..Default::default() };
    let mut f = form(&v, true);
    assert_eq!(f.params()["html"], outlook);
    if let Some(e) = f.inside_edit.as_mut() {
        e.compose.body.push_str(" now");
    }
    let p = f.params();
    assert!(p["html"].as_str().is_some_and(|h| h != outlook && h.contains("now")), "{p}");
    let plain = Vacation { enabled: true, text: "Away until Monday".into(), ..Default::default() };
    let mut f = form(&plain, true);
    assert!(f.params().get("html").is_none(), "plain and unchanged: no HTML");
    if let Some(e) = f.inside_edit.as_mut() {
        e.compose.body.push_str(" now");
    }
    assert!(f.params()["html"].as_str().is_some_and(|h| h.contains("now")));
}

/// File › Info says when they start and stop as the dialog shows them: local days and times, a
/// whole day as its day alone; days alone (an earlier Quatrelle's Sieve script) as they are.
#[test]
fn info_says_the_moments_as_local_days_and_times() {
    let v = Vacation {
        enabled: true,
        text: "Away".into(),
        from: Some("2026-12-05".into()),
        until: Some("2026-12-06".into()),
        starts: Some("2026-12-04T23:00:00Z".into()),
        ends: Some("2026-12-06T16:15:00Z".into()),
        ..Default::default()
    };
    assert_eq!(shown_when(&v, &paris()), (Some("2026-12-05".into()), Some("2026-12-06 17:15".into())));
    let whole = Vacation { starts: Some("2026-12-05T15:00:00Z".into()), ends: Some("2026-12-06T22:59:59Z".into()), ..v.clone() };
    assert_eq!(shown_when(&whole, &paris()), (Some("2026-12-05 16:00".into()), Some("2026-12-06".into())));
    let days = Vacation { starts: None, ends: None, until: None, ..v };
    assert_eq!(shown_when(&days, &paris()), (Some("2026-12-05".into()), None));
}

/// Being sent now: on, from their first moment (or day) to before their last; "Ended" past it.
#[test]
fn replies_are_sent_inside_their_moments_or_days() {
    // 2026-12-04 12:00 UTC, 13:00 in Paris.
    let clock = Clock::new(1_796_385_600, 3600).in_zone(Zone::named("Europe/Paris"));
    let v = Vacation { enabled: true, text: "Away".into(), ..Default::default() };
    assert!(replies_now(&v, &clock) && !replies_ended(&v, &clock), "on, no end");
    let at = |starts: &str, ends: &str| Vacation { starts: Some(starts.into()), ends: Some(ends.into()), ..v.clone() };
    assert!(replies_now(&at("2026-12-04T12:00:00Z", "2026-12-04T12:00:01Z"), &clock));
    assert!(!replies_now(&at("2026-12-04T12:00:01Z", "2026-12-05T00:00:00Z"), &clock), "not started");
    let ended = at("2026-12-01T00:00:00Z", "2026-12-04T12:00:00Z");
    assert!(!replies_now(&ended, &clock) && replies_ended(&ended, &clock), "ended at its last second");
    // Days alone: today in Paris is the 4th, its last day included.
    let days = |from: Option<&str>, until: Option<&str>| Vacation { from: from.map(Into::into), until: until.map(Into::into), ..v.clone() };
    assert!(replies_now(&days(Some("2026-12-04"), Some("2026-12-04")), &clock));
    assert!(!replies_now(&days(Some("2026-12-05"), None), &clock));
    assert!(replies_ended(&days(None, Some("2026-12-03")), &clock));
    assert!(!replies_now(&Vacation { enabled: false, ..v }, &clock), "off");
}
