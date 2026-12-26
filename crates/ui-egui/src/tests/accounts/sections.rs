// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The File page's Info and Options show one section at a time, chosen in a column on the left.

use super::*;
use crate::backstage::Page;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1600.0);

/// What the page draws once it has settled.
fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..4 {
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

fn has(texts: &[String], wanted: &str) -> bool {
    texts.iter().any(|t| t == wanted)
}

/// Each section shows its own cards and the column names them all.
#[test]
fn a_section_shows_only_its_cards() {
    let (mut a, dir) = app("sections-cards");
    let ctx = egui::Context::default();
    let id = a.session.accounts.first().map(|x| x.config.id.clone());
    assert!(id.is_some());
    for (page, section, shown, hidden) in [
        (Page::Options, "general", "Theme", "Reading pane"),
        (Page::Options, "mail", "Reading pane", "Theme"),
        (Page::Options, "search", "Attachments", "Reading pane"),
        (Page::Options, "junk", "Blocked senders", "Reading pane"),
        (Page::Options, "security", "Privacy", "Blocked senders"),
        (Page::Options, "data", "Keep mail from the last", "Privacy"),
        (Page::Info, "account", "Account settings", "Manage rules"),
        (Page::Info, "rules", "Manage rules", "Account settings"),
    ] {
        crate::tests::open_at(&mut a, page, section);
        let t = texts(&ctx, &mut a);
        assert!(has(&t, shown), "{section}: {t:?}");
        assert!(!has(&t, hidden), "{section} has no {hidden}: {t:?}");
    }
    // The column: the sections of Options, each a button a screen reader reads.
    crate::tests::open_at(&mut a, Page::Options, "mail");
    let t = texts(&ctx, &mut a);
    for name in ["General", "Mail", "Calendar", "Teams", "Assistant", "Search", "Junk Email", "Security and privacy", "Data"] {
        assert!(has(&t, name), "{name}: {t:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Clicking a name in the column shows that section; the page keeps it from one opening to the
/// next, and one it doesn't have leaves the first.
#[test]
fn the_section_last_seen_is_kept_and_an_unknown_one_shows_the_first() {
    let (mut a, dir) = app("sections-kept");
    let ctx = egui::Context::default();
    a.act(crate::Action::Backstage(Page::Options));
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Theme"), "the first section: {t:?}");
    let at = settled_text_at(&ctx, &mut a, "Junk Email", SIZE).expect("its name in the column");
    click_at(&ctx, &mut a, at, 1, SIZE);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Blocked senders") && !has(&t, "Theme"), "{t:?}");
    // Closed and opened again: where it was.
    a.ui.backstage = None;
    frame_sized(&ctx, &mut a, vec![], SIZE);
    a.act(crate::Action::Backstage(Page::Options));
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Blocked senders"), "kept: {t:?}");
    // Info keeps its own.
    a.act(crate::Action::Backstage(Page::Info));
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Account settings"), "Info starts at its first: {t:?}");
    // A section the page doesn't have: the first, with no error.
    crate::tests::open_at(&mut a, Page::Options, "nonsense");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Theme"), "{t:?}");
    crate::tests::open_at(&mut a, Page::Info, "");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Account settings"), "{t:?}");
    let _ = std::fs::remove_dir_all(dir);
}
