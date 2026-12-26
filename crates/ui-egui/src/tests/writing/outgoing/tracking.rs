// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: above a message sent from here, its votes counted and what became of it for each
//! recipient, those unfolded on demand; what doesn't count, apart; in a narrow window, and in a
//! language read from right to left.

use quatrelle_engine::mime;
use quatrelle_engine::model::MessageKey;

use super::*;
use crate::tests::list::follow_up::{Textures, frame_with_size};

const SIZE: egui::Vec2 = egui::vec2(1500.0, 900.0);
const ID: &str = "lunch@example.org";

fn add(a: &mut MailApp, folder: &str, raw: &str, at: i64, choices: &[&str]) -> MessageKey {
    let store = a.session.store.clone().unwrap();
    let mut st = store.load_folder("sample", folder).unwrap();
    let key = MessageKey { account: "sample".into(), folder: folder.into(), validity: st.validity, uid: st.uid_next };
    let mut m = mime::summary_from_full(raw.as_bytes(), key.clone(), Default::default(), 0, NOW + at);
    // Its source here, what it is is known.
    m.kind = mime::message_kind(raw.as_bytes());
    m.date = NOW + at;
    m.voting = choices.iter().map(|c| c.to_string()).collect();
    st.uid_next += 1;
    st.messages.push(m);
    store.write_body(&key, raw.as_bytes()).unwrap();
    store.save_folder("sample", folder, &st).unwrap();
    a.session.apply(quatrelle_engine::model::Event::FolderChanged { account: "sample".into(), folder: folder.into() });
    key
}

fn vote(a: &mut MailApp, from: &str, choice: &str, at: i64) {
    add(a, "INBOX", &format!("From: {from}\r\nSubject: {choice}: Lunch on Friday?\r\nIn-Reply-To: <{ID}>\r\n\r\n"), at, &[]);
}

/// A message sent to four people, asking for a vote and for both receipts, and what came back.
fn sent(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, MessageKey) {
    let (mut a, dir) = app(name);
    let me = a.session.accounts[0].config.email.clone();
    let head = format!(
        "X-Quatrelle-Delivery-Receipt: asked\r\nDisposition-Notification-To: {me}\r\nFrom: {me}\r\nTo: Ana Silva <ana@example.com>, Kai Brandt <kai@example.com>\r\n\
         Cc: Lea Moreau <lea@example.com>, noor@example.com\r\nSubject: Lunch on Friday?\r\nMessage-ID: <{ID}>\r\n\r\nShall we have lunch together on Friday?\r\n"
    );
    let key = add(&mut a, "Sent", &head, -9_000, &["Yes", "No", "Maybe"]);
    vote(&mut a, "Ana Silva <ana@example.com>", "No", -8_000);
    vote(&mut a, "Ana Silva <ana@example.com>", "Yes", -7_000);
    vote(&mut a, "Lea Moreau <lea@example.com>", "Yes", -6_000);
    vote(&mut a, "eve@evil.example", "No", -5_000);
    let report = format!(
        "From: postmaster@mx.example\r\nSubject: Report\r\nContent-Type: multipart/report; report-type=delivery-status; boundary=b\r\n\r\n\
         --b\r\nContent-Type: message/delivery-status\r\n\r\nOriginal-Envelope-Id: {ID}\r\n\r\nFinal-Recipient: rfc822; ana@example.com\r\nAction: delivered\r\n\
         \r\nFinal-Recipient: rfc822; noor@example.com\r\nAction: failed\r\n\r\n--b--\r\n"
    );
    add(&mut a, "INBOX", &report, -8_900, &[]);
    let receipt = format!(
        "From: Ana Silva <ana@example.com>\r\nSubject: Read\r\nContent-Type: multipart/report; report-type=disposition-notification; boundary=b\r\n\r\n\
         --b\r\nContent-Type: message/disposition-notification\r\n\r\nFinal-Recipient: rfc822; ana@example.com\r\nOriginal-Message-ID: <{ID}>\r\n\
         Disposition: manual-action/MDN-sent-manually; displayed\r\n\r\n--b--\r\n"
    );
    add(&mut a, "INBOX", &receipt, -8_100, &[]);
    a.run("folder.open", json!({"account": "sample", "folder": "Sent"}));
    a.run("list.open", json!({"key": key.to_id()}));
    let ctx = egui::Context::default();
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    (a, dir, ctx, key)
}

/// The texts drawn once what was opened has settled.
fn drawn(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<String> {
    for _ in 0..3 {
        frame_sized(ctx, a, vec![], size);
    }
    let shapes = frame_shapes(ctx, a, vec![], size);
    shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect()
}

/// The counts, then each recipient on demand; nothing to vote with on one's own message, and
/// what isn't counted says why.
#[test]
fn a_sent_message_shows_its_votes_and_each_recipient() {
    let (mut a, dir, ctx, _) = sent("tracking-card");
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
    assert!(nodes.iter().any(|(_, n)| n.label() == Some("Yes: 2") || n.value() == Some("Yes: 2")), "a screen reader says the counts");
    let texts = drawn(&ctx, &mut a, SIZE);
    for said in ["Yes: 2", "No: 0", "Maybe: 0", "No answer: 2", "Delivered: 1", "Not delivered: 1", "Read: 1"] {
        assert!(texts.iter().any(|t| t == said), "{said}: {texts:?}");
    }
    assert!(texts.iter().any(|t| t.starts_with("eve@evil.example (Answered No,") && t.contains("wasn't sent to this address")), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("asks for a vote") || t.contains("Answered Yes")), "{texts:?}");
    let at = settled_text_at(&ctx, &mut a, "Show each recipient", SIZE).unwrap();
    click_at(&ctx, &mut a, at, 1, SIZE);
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t == "Ana Silva <ana@example.com>") && texts.iter().any(|t| t.starts_with("Answered Yes, ")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Hide the recipients") && texts.iter().any(|t| t == "No answer yet"), "{texts:?}");
    // One more answer while it's shown is counted, a moment later.
    vote(&mut a, "kai@example.com", "Maybe", 0);
    a.services = Box::new(NullServices(NOW + 60));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t == "Maybe: 1") && texts.iter().any(|t| t == "No answer: 1"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A thousand recipients: only the rows in sight are laid out.
#[test]
fn a_long_list_lays_out_what_is_in_sight() {
    let (mut a, dir, ctx, _) = sent("tracking-long");
    let to: Vec<String> = (0..1_000).map(|n| format!("p{n}@example.com")).collect();
    let me = a.session.accounts[0].config.email.clone();
    let raw = format!("From: {me}\r\nTo: {}\r\nSubject: All\r\nMessage-ID: <all@example.org>\r\n\r\nHi\r\n", to.join(",\r\n "));
    let key = add(&mut a, "Sent", &raw, -100, &["Yes", "No"]);
    a.run("list.open", json!({"key": key.to_id()}));
    let at = settled_text_at(&ctx, &mut a, "Show each recipient", SIZE).unwrap();
    click_at(&ctx, &mut a, at, 1, SIZE);
    let rows = drawn(&ctx, &mut a, SIZE).iter().filter(|t| *t == "No answer yet").count();
    assert!((2..20).contains(&rows), "{rows}");
    let _ = std::fs::remove_dir_all(dir);
}

/// In a narrow window nothing goes past its edge; in Arabic and Hebrew it's drawn as well.
#[test]
fn it_fits_a_narrow_window_and_reads_right_to_left() {
    let (mut a, dir, ctx, key) = sent("tracking-narrow");
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("tracking-unfolded").with(key.to_id()), true));
    let narrow = egui::vec2(900.0, 1100.0);
    for code in ["en", "ar", "he"] {
        a.ui.language = code.into();
        for _ in 0..4 {
            frame_sized(&ctx, &mut a, vec![], narrow);
        }
        let shapes = frame_shapes(&ctx, &mut a, vec![], narrow);
        let want = tl!("Hide the recipients");
        let shown: Vec<&egui::epaint::TextShape> = shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t) } else { None }).collect();
        let ours =
            shown.iter().filter(|t| t.galley.text() == want || t.galley.text().contains("Ana Silva <") || t.galley.text().contains("eve@evil"));
        let mut n = 0;
        for t in ours {
            let r = t.visual_bounding_rect();
            assert!(r.left() >= 0.0 && r.right() <= narrow.x + 0.5, "{code}: {:?} at {r:?}", t.galley.text());
            n += 1;
        }
        assert_eq!(crate::i18n::current().code(), code);
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert!(n >= 2, "{code}: {n} of them drawn");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Light and dark, its recipients unfolded, and narrower from right to left (painted into
/// `QUATRELLE_FRAME_PNG` when set).
#[test]
fn it_draws_light_and_dark_and_from_right_to_left() {
    let (mut a, dir, ctx, key) = sent("tracking-shots");
    let mut tex = Textures::default();
    // A context of its own: the textures are taken from its first frame.
    drop(ctx);
    let ctx = egui::Context::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let picture = |name: &str| pictures.as_ref().map(|d| d.join(format!("{name}.png")));
    for (name, dark, code, size, open) in [
        ("tracking-light-folded", false, "en", (1280, 800), false),
        ("tracking-light", false, "fr", (1280, 800), true),
        ("tracking-dark", true, "en", (1280, 800), true),
        ("tracking-narrow", false, "de", (900, 900), true),
        ("tracking-rtl", true, "he", (1280, 900), true),
    ] {
        a.ui.dark = Some(dark);
        a.ui.language = code.into();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("tracking-unfolded").with(key.to_id()), open));
        for _ in 0..6 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
        }
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], picture(name), size);
        let want = if open { tl!("Hide the recipients") } else { tl!("Show each recipient") };
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert!(text_at(&shapes, want).is_some(), "{name}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// One's own poll that came back to oneself, filed in an ordinary folder, can still be answered;
/// what isn't counted for want of its source is said, with where to ask for more.
#[test]
fn ones_own_poll_can_be_answered_and_what_isnt_here_is_said() {
    let (mut a, dir, ctx, key) = sent("tracking-own-poll");
    let me = a.session.accounts[0].config.email.clone();
    let raw = format!("From: {me}\r\nTo: {me}, ana@example.com\r\nSubject: Tea?\r\nMessage-ID: <tea@example.org>\r\n\r\nTea?\r\n");
    let own = add(&mut a, "Projects", &raw, -100, &["Yes", "No"]);
    a.run("folder.open", json!({"account": "sample", "folder": "Projects"}));
    a.run("list.open", json!({"key": own.to_id()}));
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t.contains("asks for a vote")) && texts.iter().any(|t| t == "No answer: 2"), "{texts:?}");
    for n in 0..30 {
        vote(&mut a, "kai@example.com", "Maybe", -4_000 + n);
        let store = a.session.store.clone().unwrap();
        let last = store.load_folder("sample", "INBOX").unwrap().messages.iter().map(|m| m.key.clone()).max_by_key(|k| k.uid).unwrap();
        store.remove_body(&last);
    }
    a.run("folder.open", json!({"account": "sample", "folder": "Sent"}));
    a.run("list.open", json!({"key": key.to_id()}));
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t == "Answers and receipts being downloaded: 20"), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("Answers and receipts not downloaded, so not counted: 10.")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Maybe: 0"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}
