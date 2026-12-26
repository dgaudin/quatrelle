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

/// The words drawn in the main window, once it has settled.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..3 {
        frame_sized(ctx, a, vec![], SIZE);
    }
    frame_shapes(ctx, a, vec![], SIZE)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// While the replies of the account on screen are being sent, a bar over the panes says so with
/// Turn off (issue #330); not before they start, once they've ended, while they're off, or over
/// another account. Turn off saves them off,
/// their words and moments kept, no HTML (the server keeps its formatting).
#[test]
fn a_bar_says_while_replies_are_being_sent() {
    // The window's clock: 2026-10-14 12:00, in UTC.
    let (mut a, _) = app("replies-bar");
    let id =
        a.session.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    a.session.set_view(quatrelle_engine::View::Folder { account: id.clone(), folder: "INBOX".into() });
    let ctx = egui::Context::default();
    let set = |a: &mut MailApp, v: &Vacation| {
        a.session.apply(quatrelle_engine::model::Event::Vacation { account: id.clone(), vacation: Some(v.clone()), error: None });
        drawn(&ctx, a)
    };
    // Wednesday 11:00 to Monday 07:30.
    let on = Vacation {
        enabled: true,
        subject: "Away".into(),
        text: "Back on Monday".into(),
        html: Some("<p>Back on <b>Monday</b></p>".into()),
        from: Some("2026-10-14".into()),
        until: Some("2026-10-19".into()),
        starts: Some("2026-10-14T11:00:00Z".into()),
        ends: Some("2026-10-19T07:30:00Z".into()),
        ..Default::default()
    };
    let bar = "Automatic replies are on";
    let words = set(&mut a, &on);
    assert!(words.iter().any(|w| w == bar) && words.iter().any(|w| w == "zoe@studio.example: until 2026-10-19 07:30"), "{words:?}");
    // As in Outlook, only for the account on screen: not over another account's folder.
    let zoe = a.session.view.clone();
    a.session.set_view(quatrelle_engine::View::Folder { account: "sample".into(), folder: "INBOX".into() });
    assert!(!drawn(&ctx, &mut a).iter().any(|w| w == bar), "another account on screen");
    a.session.set_view(zoe);
    for (why, v) in [
        ("not started", Vacation { starts: Some("2026-10-14T12:30:00Z".into()), ..on.clone() }),
        ("ended", Vacation { ends: Some("2026-10-14T11:59:59Z".into()), ..on.clone() }),
        ("off", Vacation { enabled: false, ..on.clone() }),
        ("days alone, ended yesterday", Vacation { starts: None, ends: None, from: None, until: Some("2026-10-13".into()), ..on.clone() }),
    ] {
        assert!(!set(&mut a, &v).iter().any(|w| w == bar), "{why}");
    }
    let words = set(&mut a, &Vacation { starts: None, ends: None, from: Some("2026-10-14".into()), until: None, ..on.clone() });
    assert!(words.iter().any(|w| w == bar) && words.iter().any(|w| w == "zoe@studio.example"), "days alone, no end: {words:?}");
    // What Turn off saves.
    a.session.run("account.setVacation", &crate::dialogs::off_params(&id, &on)).unwrap();
    let sent = match a.session.take_jobs().as_slice() {
        [quatrelle_engine::model::Job::SetVacation { vacation, .. }] => vacation.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(sent, Vacation { enabled: false, html: None, ..on.clone() });
    // Clicked: saved off, and the bar goes.
    set(&mut a, &on);
    let at = settled_text_at(&ctx, &mut a, "Turn off", SIZE).expect("Turn off");
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert!(matches!(a.session.account(&id).unwrap().vacation, quatrelle_engine::VacationState::Loading), "saved");
    assert!(!drawn(&ctx, &mut a).iter().any(|w| w == bar));
}

/// An empty date box says how to write a day in the window's language (issue #330): JJJJ-MM-TT in
/// German, in both of the replies' boxes; it said YYYY-MM-DD in English in every language.
#[test]
fn an_empty_date_box_speaks_the_windows_language() {
    let (mut a, _) = app("replies-date-hint");
    a.ui.language = "de".into();
    let ctx = egui::Context::default();
    a.ui.dialog = Some(Dialog::vacation("sample", &Vacation { enabled: true, ..Default::default() }, false, false, &paris()));
    if let Some(Dialog::Vacation(f)) = &mut a.ui.dialog {
        f.dated = true;
    }
    let words = drawn(&ctx, &mut a);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    assert_eq!(words.iter().filter(|w| *w == "JJJJ-MM-TT").count(), 2, "{words:?}");
    assert!(!words.iter().any(|w| w == "YYYY-MM-DD"), "{words:?}");
}

/// Replies another program's filters send (issue #243): the bar says they're on and where they
/// come from, with no Turn off (they're turned off in that program). And theirs beside
/// Quatrelle's (issue #330): said in the dialog and in File › Info, with what to do.
#[test]
fn another_programs_replies_are_said_not_turned_off_here() {
    let (mut a, _) = app("replies-theirs");
    let id =
        a.session.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    a.session.set_view(quatrelle_engine::View::Folder { account: id.clone(), folder: "INBOX".into() });
    let ctx = egui::Context::default();
    let sogo = Vacation { enabled: true, subject: "Away".into(), text: "Back on Monday.".into(), sent_by: Some("sogo".into()), ..Default::default() };
    a.session.apply(quatrelle_engine::model::Event::Vacation { account: id.clone(), vacation: Some(sogo), error: None });
    let words = drawn(&ctx, &mut a);
    assert!(words.iter().any(|w| w == "Automatic replies are on"), "{words:?}");
    assert!(words.iter().any(|w| w == "Sent by your other filters on the server (“sogo”): turn them off where they were made"), "{words:?}");
    assert!(!words.iter().any(|w| w == "Turn off"), "not turned off here: {words:?}");
    assert!(a.replies_on().iter().all(|r| r.off.is_none()));

    // Ours on, and theirs beside them: the dialog and File › Info say so.
    let both = Vacation { enabled: true, text: "Away".into(), also: Some("roundcube".into()), ..Default::default() };
    let (words, _) = dialog("replies-also", &both, false, false);
    assert!(words.iter().any(|w| w.starts_with("Your other filters on the server (“roundcube”) send an automatic reply too.")), "{words:?}");
    crate::tests::open_at(&mut a, crate::backstage::Page::Info, "replies");
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.clone());
    }
    frame_sized(&ctx, &mut a, vec![], SIZE);
    a.session.apply(quatrelle_engine::model::Event::Vacation { account: id.clone(), vacation: Some(both), error: None });
    let words = drawn(&ctx, &mut a);
    let said = "On, and your other filters on the server (“roundcube”) send one too: turn one of them off";
    assert!(words.iter().any(|w| w == said), "{words:?}");
}
