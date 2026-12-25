// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the properties of a message being written, opened from its Options; what a message
//! read says of itself above it; and one that has expired, struck in the list and still there.

use quatrelle_engine::model::{Sensitivity, SentCopy};
use quatrelle_engine::{Compose, MessageOptions};

use super::markdown::{compose, writing};
use super::*;
use crate::dialogs::PropertiesForm;

const SIZE: egui::Vec2 = egui::vec2(2600.0, 1000.0);

/// The form of a message with everything asked for, for the tour.
pub(crate) fn filled(a: &MailApp) -> PropertiesForm {
    let mut c = Compose { account: "sample".into(), importance: 1, reply_to: "ann@contoso.example".into(), ..Default::default() };
    c.send_after = Some(a.session.clock.now + 3600);
    c.options = MessageOptions { sensitivity: Sensitivity::Confidential, expires: a.session.clock.now + 9000, ..Default::default() };
    c.options.send.copy = SentCopy::None;
    PropertiesForm::new(&c, &a.session.clock)
}

fn drawn(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<String> {
    frame_shapes(ctx, a, vec![], size)
        .iter()
        .filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None })
        .collect()
}

fn click(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("{label} isn't drawn: {:?}", drawn(ctx, a, SIZE)));
    click_at(ctx, a, at, 1, SIZE);
}

/// The Options tab leads to them; Cancel changes nothing, OK all of it at once, and the button
/// then says what's set.
#[test]
fn options_open_the_properties_and_ok_keeps_them() {
    let (mut a, dir, ctx) = writing("properties");
    click(&ctx, &mut a, "Options");
    click(&ctx, &mut a, "Properties");
    assert!(a.ui.dialog.as_ref().is_some_and(crate::Dialog::for_compose), "shown with the message");
    click(&ctx, &mut a, "Ask for a receipt when it's delivered");
    click(&ctx, &mut a, "Cancel");
    assert!(a.ui.dialog.is_none() && compose(&a).options.is_plain(), "Cancel keeps nothing");
    click(&ctx, &mut a, "Properties");
    click(&ctx, &mut a, "Ask for a receipt when it's delivered");
    click(&ctx, &mut a, "Ask for a receipt when it's read");
    click(&ctx, &mut a, "Keep none");
    click(&ctx, &mut a, "Expires after");
    if let Some(crate::Dialog::Properties(f)) = &mut a.ui.dialog {
        f.options.sensitivity = Sensitivity::Private;
        f.importance = 1;
    }
    click(&ctx, &mut a, "OK");
    let c = compose(&a);
    assert!(a.ui.dialog.is_none());
    assert_eq!((c.importance, c.read_receipt, c.options.sensitivity), (1, true, Sensitivity::Private));
    assert_eq!((c.options.send.delivery_receipt, &c.options.send.copy), (true, &SentCopy::None));
    assert!(c.options.expires > a.session.clock.now && c.send_after.is_none());
    let said = crate::dialogs::options_said(Some(&a.session), &c, &a.session.clock);
    assert_eq!(said.len(), 4, "{said:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A time already passed, or an address that isn't one, holds OK back and says why.
#[test]
fn what_cant_be_kept_holds_ok_back() {
    let (mut a, dir, ctx) = writing("properties-wrong");
    for wrong in ["past", "nonsense", "address"] {
        let mut f = PropertiesForm::new(&compose(&a), &a.session.clock);
        match wrong {
            "past" => (f.expires.on, f.expires.day) = (true, "2001-01-01".into()),
            "nonsense" => (f.later.on, f.later.time) = (true, "noon".into()),
            _ => f.reply_to = "nobody at all".into(),
        }
        a.ui.dialog = Some(crate::Dialog::Properties(Box::new(f)));
        let says = if wrong == "address" { "Check these addresses." } else { "Pick a time in the future." };
        assert!(settled_text_at(&ctx, &mut a, says, SIZE).is_some(), "{wrong}");
        click(&ctx, &mut a, "OK");
        assert!(a.ui.dialog.is_some() && compose(&a).options.is_plain() && compose(&a).send_after.is_none(), "{wrong}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Everything in it has a name for a screen reader, and it fits a narrow window, its buttons in
/// sight.
#[test]
fn it_is_named_and_fits_a_narrow_window() {
    let (mut a, dir, ctx) = writing("properties-narrow");
    ctx.enable_accesskit();
    a.ui.dialog = Some(crate::Dialog::Properties(Box::new(filled(&a))));
    let narrow = egui::vec2(420.0, 520.0);
    for _ in 0..6 {
        frame_sized(&ctx, &mut a, vec![], narrow);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], narrow);
    let ok = text_at(&shapes, "OK").expect("OK is in sight");
    assert!(ok.x < narrow.x && ok.y < narrow.y, "{ok:?}");
    let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
    let labels: Vec<String> = nodes.iter().filter_map(|(_, n)| n.label().map(str::to_string)).collect();
    for name in ["Don't send before, Day", "Don't send before, Time", "Expires after, Day", "Expires after, Time"] {
        assert!(labels.iter().any(|l| l == name), "{name}: {labels:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// What an agent asks to send is described with where its copy goes, or that none is kept.
#[test]
fn a_message_an_agent_would_send_says_its_options() {
    let (mut a, dir, _) = writing("properties-agent");
    a.run("compose.update", json!({"sentCopy": "none", "deliveryReceipt": true, "sensitivity": "personal"}));
    let said = crate::dialogs::options_said(Some(&a.session), &compose(&a), &a.session.clock);
    assert_eq!(said, ["Sensitivity: Personal", "Asks for a delivery receipt", "No copy of it will be kept"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Above the message read: its sensitivity and that it has expired; in the list, it's struck and
/// said to have expired, and it's still there.
#[test]
fn an_expired_message_is_struck_and_stays() {
    let (mut a, dir) = app("properties-expired");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let before = a.session.list.len();
    let key = a.session.list[0].key.clone();
    let lines = |ctx: &egui::Context, a: &mut MailApp| {
        let shapes = frame_shapes(ctx, a, vec![], SIZE);
        shapes.iter().filter(|s| matches!(s, egui::Shape::LineSegment { points, .. } if points[0].y == points[1].y)).count()
    };
    for list in [quatrelle_engine::ReadingPane::Right, quatrelle_engine::ReadingPane::Off] {
        a.session.prefs.reading_pane = list;
        std::sync::Arc::make_mut(&mut a.session.list[0]).expires = 0;
        frame_sized(&ctx, &mut a, vec![], SIZE);
        let plain = lines(&ctx, &mut a);
        std::sync::Arc::make_mut(&mut a.session.list[0]).expires = a.session.clock.now - 60;
        assert_eq!(lines(&ctx, &mut a), plain + 1, "struck");
        std::sync::Arc::make_mut(&mut a.session.list[0]).expires = a.session.clock.now + 60;
        assert_eq!(lines(&ctx, &mut a), plain, "not before its time");
    }
    a.session.prefs.reading_pane = quatrelle_engine::ReadingPane::Right;
    a.run("list.open", json!({"key": key.to_id()}));
    let past = "Thu, 01 Jan 2015 08:00:00 +0000";
    a.session.apply(MailEvent::Body {
        key,
        raw: format!("From: ana@example.com\r\nSubject: Offer\r\nSensitivity: Private\r\nExpires: {past}\r\n\r\nHi\r\n").into_bytes(),
    });
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t == "The sender marked this message as private."), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("This message expired on ") && t.ends_with("It stays here until you delete it.")), "{texts:?}");
    assert_eq!(a.session.list.len(), before);
    let _ = std::fs::remove_dir_all(dir);
}

/// A delivery report that matches nothing sent is shown as that, not as what it claims.
#[test]
fn a_report_about_nothing_sent_isnt_believed() {
    let (mut a, dir) = app("properties-report");
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let key = a.session.list[0].key.clone();
    a.run("list.open", json!({"key": key.to_id()}));
    let raw = b"From: MAILER-DAEMON@mx.example.com\r\nSubject: Report\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/report; report-type=delivery-status; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nReport.\r\n\
        --b\r\nContent-Type: message/delivery-status\r\n\r\nOriginal-Envelope-Id: never@example.com\r\nReporting-MTA: dns; mx.example.com\r\n\r\n\
        Final-Recipient: rfc822; victim@example.com\r\nAction: failed\r\nStatus: 5.0.0\r\n\r\n--b--\r\n";
    a.session.apply(MailEvent::Body { key: key.clone(), raw: raw.to_vec() });
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t.starts_with("This delivery report matches no message")), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("Not delivered to")), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// One that knows a message really sent is believed for those it went to, not for whoever it names.
#[test]
fn a_report_naming_someone_else_isnt_vouched_for() {
    let (mut a, dir) = app("properties-report-else");
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let sent = a.session.folder_state("sample", "Sent").messages.iter().find(|m| !m.message_id.is_empty() && !m.to.is_empty()).cloned().unwrap();
    let to = sent.to[0].email.clone();
    let key = a.session.list[0].key.clone();
    a.run("list.open", json!({"key": key.to_id()}));
    let raw = format!(
        "From: MAILER-DAEMON@mx.example.com\r\nSubject: Report\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/report; report-type=delivery-status; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nReport.\r\n\
         --b\r\nContent-Type: message/delivery-status\r\n\r\nOriginal-Envelope-Id: {}\r\nReporting-MTA: dns; mx.example.com\r\n\r\n\
         Final-Recipient: rfc822; {to}\r\nAction: delivered\r\nStatus: 2.0.0\r\n\r\n\
         Final-Recipient: rfc822; victim@example.com\r\nAction: delivered\r\nStatus: 2.0.0\r\n\r\n--b--\r\n",
        sent.message_id
    );
    a.session.apply(MailEvent::Body { key: key.clone(), raw: raw.clone().into_bytes() });
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts.contains(&format!("Delivered to {to}")), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Delivered to victim@example.com"), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("The report names victim@example.com")), "{texts:?}");

    // Where the copy says nothing of a Bcc (JMAP), what became of one is said, and why it isn't vouched for.
    a.session.accounts.iter_mut().find(|x| x.config.id == "sample").unwrap().config.jmap = Some("https://mail.example.com".into());
    a.session.apply(MailEvent::Body {
        key: key.clone(),
        raw: raw.replace("example.com\r\nAction: delivered", "example.com\r\nAction: failed").into_bytes(),
    });
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts.contains(&"Not delivered to victim@example.com".to_string()), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("victim@example.com is in neither To nor Cc")), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The properties, the ribbon that leads to them, and an expired message read, in French, light and
/// dark, in a narrow window and in Arabic: painted into `QUATRELLE_FRAME_PNG` when set (to look at
/// them), and drawn in any case.
#[test]
fn the_properties_draw_light_dark_narrow_and_right_to_left() {
    use super::super::super::list::follow_up::{Textures, frame_with_size};
    use crate::i18n::{Lang, set_current};
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let picture = |name: &str| pictures.as_ref().map(|d| d.join(format!("properties-{name}.png")));
    let (mut a, dir) = app("properties-shots");
    let ctx = egui::Context::default();
    let mut tex = Textures::default();
    a.session.prefs.new_mail_window = false;
    let gone = a.session.clock.now - 3600;
    a.session.list.iter_mut().take(4).for_each(|m| std::sync::Arc::make_mut(m).expires = gone);
    let key = a.session.list[0].key.clone();
    a.run("list.open", json!({"key": key.to_id()}));
    let raw = b"From: ana@example.com\r\nSubject: Offre\r\nSensitivity: Company-Confidential\r\nExpires: Thu, 01 Jan 2015 08:00:00 +0000\r\n\r\nBonjour\r\n";
    a.session.apply(MailEvent::Body { key, raw: raw.to_vec() });
    let mut shoot = |a: &mut MailApp, name: &str, size: (usize, usize)| {
        for _ in 0..8 {
            frame_with_size(&ctx, a, &mut tex, vec![], None, size);
        }
        let (_, shapes) = frame_with_size(&ctx, a, &mut tex, vec![], picture(name), size);
        assert!(!shapes.is_empty(), "{name}");
    };
    a.ui.language = "fr".into();
    shoot(&mut a, "lu-clair", (1280, 800));
    a.session.prefs.reading_pane = quatrelle_engine::ReadingPane::Bottom;
    shoot(&mut a, "lu-tableau", (1280, 800));
    a.session.prefs.reading_pane = quatrelle_engine::ReadingPane::Right;
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ana@example.com", "subject": "Offre", "body": "Bonjour", "deliveryReceipt": true}));
    shoot(&mut a, "ruban", (1700, 800));
    a.ui.editor.as_mut().expect("the message is drawn").tab = crate::rich_edit::ComposeTab::Options;
    shoot(&mut a, "ruban", (1700, 800));
    for (dark, name) in [(false, "clair"), (true, "sombre")] {
        a.ui.dark = Some(dark);
        let mut f = filled(&a);
        f.options.send.copy = SentCopy::Folder("Projects".into());
        f.folder = "Projects".into();
        a.ui.dialog = Some(crate::Dialog::Properties(Box::new(f)));
        shoot(&mut a, name, (1000, 800));
    }
    a.ui.dark = Some(false);
    a.ui.dialog = None;
    shoot(&mut a, "ferme", (420, 620));
    a.ui.dialog = Some(crate::Dialog::Properties(Box::new(filled(&a))));
    shoot(&mut a, "etroit", (420, 620));
    a.ui.language = "ar".into();
    a.ui.dialog = Some(crate::Dialog::Properties(Box::new(filled(&a))));
    shoot(&mut a, "arabe", (1000, 800));
    set_current(Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
