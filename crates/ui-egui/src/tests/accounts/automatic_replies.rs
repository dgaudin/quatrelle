// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an account's automatic replies (issue #330): their hours, and their formatting.

use super::*;
use quatrelle_engine::model::dates::Clock;
use quatrelle_engine::model::job::Vacation;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 900.0);

/// 2026-12-04 12:00 UTC, in Paris (winter: one hour ahead).
fn paris() -> Clock {
    Clock::new(1_796_385_600, 3600).in_zone(quatrelle_engine::model::zone::Zone::named("Europe/Paris"))
}

/// The replies' dialog drawn for `v`, the words in it, and the dialog.
fn dialog(name: &str, v: &Vacation, exchange: bool, rich: bool) -> (Vec<String>, MailApp) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    a.ui.dialog = Some(Dialog::vacation("sample", v, exchange, rich, &paris()));
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let words = frame_shapes(&ctx, &mut a, vec![], SIZE)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    (words, a)
}

/// Outlook's "Start time 16:00, End time 17:00": the moments (UTC) are shown in the local zone.
fn scheduled() -> Vacation {
    Vacation {
        enabled: true,
        text: "**Away** until Monday".into(),
        html: Some("<div><b>Away</b> until Monday</div>".into()),
        formatted: true,
        from: Some("2026-12-05".into()),
        until: Some("2026-12-06".into()),
        starts: Some("2026-12-05T15:00:00Z".into()),
        ends: Some("2026-12-06T16:00:00Z".into()),
        ..Default::default()
    }
}

/// The hours next to the days, from the server's moments in the local zone; the reply without its
/// `**` markers (it's edited formatted), and no note about saving it as plain text.
#[test]
fn the_dialog_shows_the_hours_and_the_reply_formatted() {
    let (words, _) = dialog("replies-hours", &scheduled(), true, true);
    for want in ["2026-12-05", "16:00", "2026-12-06", "17:00", "Away until Monday"] {
        assert!(words.iter().any(|w| w == want), "{want} in {words:?}");
    }
    assert!(!words.iter().any(|w| w.contains("**")), "{words:?}");
    assert!(!words.iter().any(|w| w.contains("formatted on your server")), "{words:?}");
}

/// Quatrelle's Sieve script (issue #330): plain text, and hours too. Days alone (as an earlier
/// Quatrelle wrote them) are whole days; its moments are the local times they fall on.
#[test]
fn a_sieve_server_shows_plain_text_and_hours() {
    let v =
        Vacation { enabled: true, text: "**Away**".into(), from: Some("2026-12-05".into()), until: Some("2026-12-06".into()), ..Default::default() };
    let (words, a) = dialog("replies-sieve", &v, false, false);
    assert!(words.iter().any(|w| w == "**Away**") && words.iter().any(|w| w == "00:00") && words.iter().any(|w| w == "23:59"), "{words:?}");
    let Some(Dialog::Vacation(f)) = &a.ui.dialog else { panic!("open") };
    let p = f.params();
    assert_eq!((p["fromTime"].as_str(), p["untilTime"].as_str(), p.get("html")), (Some("00:00"), Some("23:59"), None), "{p}");
    let (words, _) = dialog("replies-sieve-times", &Vacation { html: None, formatted: false, ..scheduled() }, false, false);
    assert!(["16:00", "17:00"].iter().all(|t| words.iter().any(|w| w == t)), "{words:?}");
}

/// Save sends the local times and the reply's HTML and plain words.
#[test]
fn save_sends_the_times_and_the_html() {
    let (_, a) = dialog("replies-save", &scheduled(), true, true);
    let Some(Dialog::Vacation(f)) = &a.ui.dialog else { panic!("open") };
    let p = f.params();
    assert_eq!(
        (p["from"].as_str(), p["fromTime"].as_str(), p["until"].as_str(), p["untilTime"].as_str()),
        (Some("2026-12-05"), Some("16:00"), Some("2026-12-06"), Some("17:00"))
    );
    assert_eq!(p["text"], "Away until Monday");
    assert!(p["html"].as_str().is_some_and(|h| h.contains("<b>Away</b>")), "{p}");
}

/// A sender gets one reply, not one a day; Quatrelle's Sieve script (IMAP) says lists and bulk
/// mail get none (issue #330), which Exchange's form doesn't claim.
#[test]
fn the_dialog_says_who_gets_a_reply() {
    let once = "Each sender gets one reply, not one for every message. They're kept on your mail server, so they work while this computer is off.";
    let lists = "Mailing lists, bulk mail and mail sent automatically get no reply.";
    let (words, mut a) = dialog("replies-who", &scheduled(), true, true);
    assert!(words.iter().any(|w| w == once) && !words.iter().any(|w| w == lists), "{words:?}");
    if let Some(Dialog::Vacation(f)) = &mut a.ui.dialog {
        f.sieve = true;
    }
    let ctx = egui::Context::default();
    let words: Vec<String> = frame_shapes(&ctx, &mut a, vec![], SIZE)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    assert!(words.iter().any(|w| w == once) && words.iter().any(|w| w == lists), "{words:?}");
}
