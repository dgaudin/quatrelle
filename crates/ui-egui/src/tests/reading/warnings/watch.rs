// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the mailbox-watch banner at the top of the reading pane — shown when the account
//! has an unaccepted finding, with its buttons, and gone once accepted.

use super::senders::{SIZE, deliver, spoken};
use super::*;

const IBAN_1: &str = "FR7630006000011234567890189";
const IBAN_2: &str = "FR1420041010050500013M02606";

/// A message from the supplier delivered and its source applied, so the fraud watch reads it.
fn deliver_iban(a: &mut MailApp, uid: u32, text: &str) -> MessageKey {
    let key = deliver(a, uid, ("Supplier Billing", "billing@supplier.example"), "Invoice", text);
    let d = quatrelle_engine::mime::Draft { subject: "Invoice".into(), body: text.into(), ..Default::default() };
    let raw = quatrelle_engine::mime::build(
        &d,
        &quatrelle_engine::model::EmailAddress::new("Supplier Billing", "billing@supplier.example"),
        NOW,
        &format!("<watch{uid}@x>"),
    )
    .unwrap();
    a.session.apply(MailEvent::Body { key: key.clone(), raw });
    key
}

#[test]
fn the_watch_banner_shows_the_finding_and_its_buttons_until_accepted() {
    let (mut a, dir) = app("watch-banner");
    let _ = &dir;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    // First message: the IBAN becomes the baseline, no banner.
    let key = deliver_iban(&mut a, 9900, &format!("Pay on {IBAN_1}"));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("list.open", json!({"key": key.to_id()}));
    frame(&ctx, &mut a, vec![]);
    let said = spoken(&ctx, &mut a, SIZE);
    assert!(!said.iter().any(|s| s.contains("signs of compromise")), "no banner for the baseline: {said:?}");
    // A new IBAN with the change words: the banner, with its buttons, under a title of its own: a
    // correspondent's bank details aren't a sign the account is compromised.
    deliver_iban(&mut a, 9901, &format!("Changement de coordonnées bancaires : {IBAN_2}"));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let said = spoken(&ctx, &mut a, SIZE);
    assert!(said.iter().any(|s| s == BANK), "the banner shows: {said:?}");
    assert!(!said.iter().any(|s| s.contains("signs of compromise") || s.contains("Something changed")), "not the server's title: {said:?}");
    assert!(said.iter().any(|s| s == "This is me"), "the accept button is there: {said:?}");
    assert!(said.iter().any(|s| s == "Confirm by phone"), "the phone button is there: {said:?}");
    // Accept: the banner is gone.
    a.run("security.rules.accept", json!({"account": "sample"}));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let said = spoken(&ctx, &mut a, SIZE);
    assert!(!said.iter().any(|s| s.contains("signs of compromise") || s == BANK), "accepted: no banner: {said:?}");
}

/// The banner's title for a correspondent's new bank details.
const BANK: &str = "Bank details to check before paying";

/// A rule like an intruder's is a sign of compromise, under that title; with a correspondent's new
/// bank details too, the banner has both titles.
#[test]
fn the_banner_says_compromise_for_the_server_and_bank_details_for_the_fraud() {
    use quatrelle_engine::model::organize::rulewatch::{Action as RuleAction, Condition, Rule};
    let (mut a, dir) = app("watch-titles");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    let rule = Rule {
        id: "R1".into(),
        name: "Cleanup".into(),
        enabled: true,
        unsupported: false,
        conditions: vec![Condition::SubjectContains(vec!["facture".into()])],
        actions: vec![RuleAction::Forward(vec!["x@evil.test".into()]), RuleAction::Delete],
    };
    a.session.apply(MailEvent::ServerRules {
        account: "sample".into(),
        ids: Vec::new(),
        others: Vec::new(),
        cleared: Vec::new(),
        error: None,
        watch: vec![rule],
        read: true,
        change: None,
        now: None,
    });
    let key = deliver_iban(&mut a, 9920, &format!("Pay on {IBAN_1}"));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("list.open", json!({"key": key.to_id()}));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let said = spoken(&ctx, &mut a, SIZE);
    assert!(said.iter().any(|s| s.contains("signs of compromise")), "the rule: compromise: {said:?}");
    assert!(!said.iter().any(|s| s == BANK), "no bank details yet: {said:?}");
    deliver_iban(&mut a, 9921, &format!("Changement de coordonnées bancaires : {IBAN_2}"));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let said = spoken(&ctx, &mut a, SIZE);
    assert!(said.iter().any(|s| s.contains("signs of compromise")) && said.iter().any(|s| s == BANK), "both titles: {said:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The banner's report is worked out again only when the watch changes, not at every frame of the
/// reading pane (it copied the journal and the vanished messages each time).
#[test]
fn the_watch_report_is_kept_till_the_watch_changes() {
    let (mut a, dir) = app("watch-snapshot");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let first = crate::reading::watch::snapshot(&ctx, &a.session, "sample");
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let kept = crate::reading::watch::snapshot(&ctx, &a.session, "sample");
    assert!(std::sync::Arc::ptr_eq(&first, &kept), "the same report, kept");
    // A message read by the fraud watch: the report is worked out again.
    deliver_iban(&mut a, 9910, &format!("Pay on {IBAN_1}"));
    let after = crate::reading::watch::snapshot(&ctx, &a.session, "sample");
    assert!(!std::sync::Arc::ptr_eq(&first, &after), "changed: worked out again");
    let _ = std::fs::remove_dir_all(dir);
}

/// A rule that looks like an intruder's: the banner says it in the interface's words (« Critical »,
/// never « critical »), and its « Delete the rule » asks first, naming it, nothing deleted yet.
#[test]
fn deleting_a_rule_from_the_banner_asks_first_naming_it() {
    use quatrelle_engine::model::organize::rulewatch::{Action as RuleAction, Condition, Rule};
    let (mut a, dir) = app("watch-delete-rule");
    let ctx = egui::Context::default();
    let rule = Rule {
        id: "R1".into(),
        name: "Cleanup".into(),
        enabled: true,
        unsupported: false,
        conditions: vec![Condition::SubjectContains(vec!["facture".into()])],
        actions: vec![RuleAction::Forward(vec!["x@evil.test".into()]), RuleAction::Delete],
    };
    a.session.apply(MailEvent::ServerRules {
        account: "sample".into(),
        ids: Vec::new(),
        others: Vec::new(),
        cleared: Vec::new(),
        error: None,
        watch: vec![rule],
        read: true,
        change: None,
        now: None,
    });
    let key = a.session.list.first().map(|m| m.key.clone()).expect("a message");
    a.run("list.open", json!({"key": key.to_id()}));
    let line = "Critical — the rule “Cleanup” looks like an intruder's";
    assert!(settled_text_at(&ctx, &mut a, line, SIZE).is_some(), "the banner says it in words");
    let delete = settled_text_at(&ctx, &mut a, "Delete the rule", SIZE).expect("its Delete");
    click_at(&ctx, &mut a, delete, 1, SIZE);
    match &a.ui.dialog {
        Some(Dialog::ConfirmDeleteServerRule { account, id, name, back, replace_copy }) => {
            assert_eq!((account.as_str(), id.as_str(), name.as_str(), *back, *replace_copy), ("sample", "R1", "Cleanup", false, false));
        }
        _ => panic!("asked first"),
    }
    assert!(settled_text_at(&ctx, &mut a, "Delete the rule “Cleanup” from the server?", SIZE).is_some(), "the rule named");
    let _ = std::fs::remove_dir_all(dir);
}

/// Where each text drawn that reads `text` is (its letters' rect).
fn rects(shapes: &[egui::Shape], text: &str) -> Vec<egui::Rect> {
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        })
        .collect()
}

/// Two rules that look like an intruder's, as a server lists them.
fn two_rules(a: &mut MailApp) {
    use quatrelle_engine::model::organize::rulewatch::{Action as RuleAction, Condition, Rule};
    let rule = |id: &str, name: &str| Rule {
        id: id.into(),
        name: name.into(),
        enabled: true,
        unsupported: false,
        conditions: vec![Condition::SubjectContains(vec!["facture".into()])],
        actions: vec![RuleAction::Forward(vec!["x@evil.test".into()]), RuleAction::Delete],
    };
    a.session.apply(MailEvent::ServerRules {
        account: "sample".into(),
        ids: Vec::new(),
        others: Vec::new(),
        cleared: Vec::new(),
        error: None,
        watch: vec![rule("R1", "Essai transfert dehors"), rule("R2", "Essai factures")],
        read: true,
        change: None,
        now: None,
    });
}

/// Two rules flagged and a supplier's change of bank details: every button of the banner shows
/// inside the window, each rule's under its own line, in French at 1100 points too (the second
/// rule's « Delete » was cut and « Confirm by phone » went off the pane, widening it, the
/// message's own Forward cut with it).
#[test]
fn the_banners_buttons_all_show_however_narrow_the_pane() {
    for (lang, width) in [("en", 1320.0), ("fr", 1320.0), ("fr", 1100.0)] {
        let (mut a, dir) = app(&format!("watch-banner-wrap-{lang}-{width}"));
        let ctx = egui::Context::default();
        a.ui.language = lang.into();
        let size = egui::vec2(width, 800.0);
        frame_sized(&ctx, &mut a, vec![], size);
        two_rules(&mut a);
        deliver_iban(&mut a, 9920, &format!("Pay on {IBAN_1}"));
        let key = deliver_iban(&mut a, 9921, &format!("Changement de coordonnées bancaires : {IBAN_2}"));
        a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
        a.run("list.open", json!({"key": key.to_id()}));
        for _ in 0..6 {
            frame_sized(&ctx, &mut a, vec![], size);
        }
        let shapes = frame_shapes(&ctx, &mut a, vec![], size);
        let inside = |text: &str, n: usize| {
            let found = rects(&shapes, text);
            assert!(found.len() >= n, "{lang} {width}: {n} × « {text} »: {found:?}");
            for r in found {
                assert!(r.max.x <= width - 4.0, "{lang} {width}: « {text} » goes past the window's edge: {r:?}");
            }
        };
        inside(tl!("Disable the rule"), 2);
        inside(tl!("Delete the rule"), 2);
        inside(tl!("This is me"), 1);
        inside(tl!("Confirm by phone"), 1);
        inside(tl!("Forward"), 1);
        // Each rule's buttons under its own line.
        let line =
            |name: &str| rects(&shapes, &tf!("{severity} — the rule “{name}” looks like an intruder's", severity = tl!("Critical"), name = name));
        let (first, second) = (line("Essai transfert dehors"), line("Essai factures"));
        let deletes = rects(&shapes, tl!("Delete the rule"));
        assert!(first.len() == 1 && second.len() == 1, "{lang} {width}: the rules' lines: {first:?} {second:?}");
        assert!(first[0].max.y < deletes[0].min.y && deletes[0].max.y < second[0].min.y && second[0].max.y < deletes[1].min.y, "{lang} {width}");
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A rule's finding alone says nothing of bank details: no « Confirm by phone ». Past the lines
/// the banner has room for, « and N more » says there are others.
#[test]
fn the_banner_offers_the_phone_for_bank_details_only_and_says_what_it_leaves_out() {
    let (mut a, dir) = app("watch-banner-more");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    two_rules(&mut a);
    let key = a.session.list.first().map(|m| m.key.clone()).expect("a message");
    a.run("list.open", json!({"key": key.to_id()}));
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert_eq!(rects(&shapes, "Disable the rule").len(), 2);
    assert!(rects(&shapes, "Confirm by phone").is_empty(), "no bank details: no phone");
    // Two more rules: four findings, three lines and « and 1 more ».
    use quatrelle_engine::model::organize::rulewatch::{Action as RuleAction, Condition, Rule};
    let rules: Vec<Rule> = (1..=4)
        .map(|i| Rule {
            id: format!("R{i}"),
            name: format!("Rule {i}"),
            enabled: true,
            unsupported: false,
            conditions: vec![Condition::SubjectContains(vec!["facture".into()])],
            actions: vec![RuleAction::Forward(vec!["x@evil.test".into()]), RuleAction::Delete],
        })
        .collect();
    a.session.apply(MailEvent::ServerRules {
        account: "sample".into(),
        ids: Vec::new(),
        others: Vec::new(),
        cleared: Vec::new(),
        error: None,
        watch: rules,
        read: true,
        change: None,
        now: None,
    });
    assert!(settled_text_at(&ctx, &mut a, "and 1 more", SIZE).is_some(), "the rest is said");
    let _ = std::fs::remove_dir_all(dir);
}

/// Notices that come together each show: the critical ones (a delegate added, the Inbox open to
/// all) first, never put out of sight by a warning that came after them; past three, the rest
/// wait their turn, and « and N more » says so; an ordinary notice takes the place of the one
/// before it.
#[test]
fn notices_that_come_together_each_show_the_critical_ones_first() {
    let (mut a, dir) = app("toasts-stack");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.session.notice_with("A delegate was added on this account: {who}", &[("who", "evil@outside.test")], true);
    a.session.mark_critical();
    a.session.notice_with("This account's Inbox grants access to {who} ({level})", &[("who", "Default"), ("level", "Reviewer")], true);
    a.session.mark_critical();
    a.session.notice_with("A hidden folder was found on this account: {name}", &[("name", "Cache")], true);
    a.session.notice("Draft saved", false);
    a.session.notice("Draft saved again", false);
    let delegate = settled_text_at(&ctx, &mut a, "A delegate was added on this account: evil@outside.test", SIZE).expect("the first critical");
    let inbox = settled_text_at(&ctx, &mut a, "This account's Inbox grants access to Default (Reviewer)", SIZE).expect("the second critical");
    let hidden = settled_text_at(&ctx, &mut a, "A hidden folder was found on this account: Cache", SIZE).expect("the warning, after them");
    assert!(delegate.y < inbox.y && inbox.y < hidden.y, "the critical ones first: {delegate:?} {inbox:?} {hidden:?}");
    assert!(settled_text_at(&ctx, &mut a, "and 1 more", SIZE).is_some(), "the others wait their turn: {:?}", a.ui.toasts);
    assert!(settled_text_at(&ctx, &mut a, "Draft saved", SIZE).is_none(), "three at once, and an ordinary one replaced by the next");
    // A warning after them doesn't put them out of sight.
    a.session.notice_with("A hidden folder was found on this account: {name}", &[("name", "Other")], true);
    assert!(settled_text_at(&ctx, &mut a, "A delegate was added on this account: evil@outside.test", SIZE).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// The audit page (File › Info) says each signal's finding in a whole sentence of the interface's
/// language (« les délégués a changé » was a sentence put together), each line whole however long
/// (they wrap rather than being cut at half the card), and each entry of the journal with its time.
#[test]
fn the_audit_page_says_whole_sentences_and_the_journals_times() {
    use quatrelle_engine::model::organize::rulewatch::signals::{Maybe, Signals};
    let (mut a, dir) = app("watch-page-fr");
    let ctx = egui::Context::default();
    a.ui.language = "fr".into();
    let size = egui::vec2(1100.0, 4000.0);
    frame_sized(&ctx, &mut a, vec![], size);
    let delegates = |who: &[&str]| Signals { delegates: Maybe::ok(who.iter().map(|w| w.to_string()).collect()), ..Default::default() };
    a.session.apply(MailEvent::SignalsFetched { account: "sample".into(), signals: delegates(&["assistant@contoso.example"]) });
    a.run("security.rules.accept", json!({"account": "sample"}));
    a.session.apply(MailEvent::SignalsFetched { account: "sample".into(), signals: delegates(&["assistant@contoso.example", "evil@outside.test"]) });
    crate::tests::open_at(&mut a, crate::backstage::Page::Info, "security");
    for _ in 0..6 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let line = tf!("{severity} — this account's delegates changed", severity = tl!("Critical"));
    assert!(line.starts_with("Critique — ") && line.contains("ont changé"), "a sentence of French's own: {line}");
    let drawn: Vec<&egui::Shape> = shapes.iter().filter(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == line)).collect();
    assert!(!drawn.is_empty(), "the finding's line is on the page");
    for s in drawn {
        if let egui::Shape::Text(t) = s {
            assert!(!t.galley.elided, "whole, not cut short: {line}");
        }
    }
    // The journal's entry: its day and its time, and what it's about in words.
    let entry = tf!("{at} — {severity}: {what}", at = "", severity = tl!("Critical"), what = tl!("Delegates"));
    let entry = entry.trim_start();
    let texts: Vec<String> =
        shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect();
    assert!(texts.iter().any(|t| t.ends_with(entry) && t.contains("12:00")), "the entry with its time: {entry} in {texts:?}");
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
