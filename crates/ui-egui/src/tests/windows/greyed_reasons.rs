// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a button greyed out with a reason says it as the pointer rests on it — on the
//! ribbon, in a group drawn compact, in the menu of a group folded — and a contact group's card
//! greys its Edit as the ribbon does, saying why.

use quatrelle_engine::model::pim::{BookInfo, StoredCard};
use quatrelle_engine::model::vcard::Card;

use super::*;
use crate::RibbonTab;

/// Why an Exchange contact group isn't categorized here, and why one with more members than are
/// read isn't changed (the engine's words, as the ribbon says them: a sentence, its first letter a
/// capital).
const GROUP: &str = "On Exchange, only a contact group's name, members and note are changed here";
const TOO_MANY: &str = "This contact group has more members than are read here: changed here, it would lose them";
/// Why Cancel all is greyed with nothing going on.
const NOTHING: &str = "Nothing going on can be stopped";

/// Where each `text` is drawn, top first.
fn drawn_at(shapes: &[egui::Shape], text: &str) -> Vec<egui::Pos2> {
    let mut at: Vec<egui::Pos2> = shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.rect.center().to_vec2()),
            _ => None,
        })
        .collect();
    at.sort_by(|a, b| a.y.total_cmp(&b.y));
    at
}

/// Whether `said` is drawn once the pointer has rested at `at` a moment (a tooltip waits a little).
fn rests_and_says(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2, said: &str, size: egui::Vec2) -> bool {
    frame_sized(ctx, a, vec![Event::PointerMoved(at)], size);
    (0..90).any(|_| text_at(&frame_shapes(ctx, a, vec![], size), said).is_some())
}

/// Away from every button: no tooltip left showing for the next look.
fn away(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) {
    frame_sized(ctx, a, vec![Event::PointerMoved(egui::pos2(size.x - 4.0, size.y - 4.0))], size);
    for _ in 0..10 {
        frame_sized(ctx, a, vec![], size);
    }
}

/// The sample on an Exchange account, with a contact group in its server's Contacts, of more
/// members than are read, picked in People.
fn with_exchange_group(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    a.session.accounts[0].config.ews = Some("https://mail.contoso.example/EWS/Exchange.asmx".into());
    let account = a.session.accounts[0].config.id.clone();
    let p = a.session.pim_mut(&account);
    p.books.push(BookInfo { id: "ews:contacts".into(), name: "Contacts".into(), ..Default::default() });
    let team = Card { uid: "G1".into(), name: "Team".into(), extra: vec!["KIND:group".into()], members_left_out: true, ..Default::default() };
    p.cards.push(StoredCard { book: "ews:contacts".into(), href: "contact:G1".into(), etag: "k".into(), card: team, dirty: false });
    a.run("view.module", json!({"name": "people"}));
    a.session.prefs.people_view = crate::people::PeopleView::People;
    a.ui.tab = RibbonTab::Home;
    a.ui.person = Some("G1".into());
    assert!(a.session.card_change_refused("G1").is_some(), "an Exchange contact group isn't changed here");
    (a, dir, ctx)
}

/// The group's members all read, or some left out.
fn all_read(a: &mut MailApp, all: bool) {
    let account = a.session.accounts[0].config.id.clone();
    if let Some(c) = a.session.pim_mut(&account).cards.iter_mut().find(|c| c.card.uid == "G1") {
        c.card.members_left_out = !all;
    }
}

/// Cancel all, greyed with nothing going on, says why on the ribbon, and Send all with nothing in
/// the Outbox; Cancel all in its group drawn compact too (the window too narrow for its large
/// buttons), where it's a small button.
#[test]
fn a_greyed_ribbon_button_says_why_large_and_compact() {
    let (mut a, dir) = app("greyed-ribbon");
    let ctx = egui::Context::default();
    a.ui.tab = RibbonTab::SendReceive;
    let wide = egui::vec2(1320.0, 800.0);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], wide);
    }
    let at = *drawn_at(&frame_shapes(&ctx, &mut a, vec![], wide), "Cancel all").first().expect("Cancel all drawn");
    assert!(rests_and_says(&ctx, &mut a, at, NOTHING, wide), "large: the reason shows");
    away(&ctx, &mut a, wide);
    // Send all with nothing in the Outbox: why, where it said nothing at all.
    let at = *drawn_at(&frame_shapes(&ctx, &mut a, vec![], wide), "Send all").first().expect("Send all drawn");
    assert!(rests_and_says(&ctx, &mut a, at, "Nothing is waiting in the Outbox", wide), "Send all says why");
    away(&ctx, &mut a, wide);
    // Narrow enough for the Download group to be drawn compact (it never folds).
    let narrow = [700.0, 620.0, 560.0, 500.0, 460.0]
        .into_iter()
        .map(|w| egui::vec2(w, 800.0))
        .find(|&size| {
            for _ in 0..4 {
                frame_sized(&ctx, &mut a, vec![], size);
            }
            crate::RibbonGroups::of(&a.ui, quatrelle_engine::Module::Mail, RibbonTab::SendReceive).is_some_and(|g| g.compact_from <= 1)
        })
        .expect("a width that draws Download compact");
    let at = *drawn_at(&frame_shapes(&ctx, &mut a, vec![], narrow), "Cancel all").first().expect("Cancel all drawn compact");
    assert!(rests_and_says(&ctx, &mut a, at, NOTHING, narrow), "compact: the reason shows");
    let _ = std::fs::remove_dir_all(dir);
}

/// A contact group of an Exchange account: Edit and Categorize, greyed on the ribbon, say why
/// (they said nothing); folded into its group's button, Edit says it in the menu too.
#[test]
fn a_contact_groups_greyed_buttons_say_why_on_the_ribbon_and_folded() {
    let (mut a, dir, ctx) = with_exchange_group("greyed-group-ribbon");
    let wide = egui::vec2(1500.0, 800.0);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], wide);
    }
    for (label, why) in [("Edit", TOO_MANY), ("Categorize", TOO_MANY), ("Categorize", GROUP)] {
        // Its members all read, it's changed here; not categorized.
        all_read(&mut a, why == GROUP);
        let at = *drawn_at(&frame_shapes(&ctx, &mut a, vec![], wide), label).first().unwrap_or_else(|| panic!("{label} drawn"));
        assert!(rests_and_says(&ctx, &mut a, at, why, wide), "{label}: the reason shows");
        away(&ctx, &mut a, wide);
    }
    all_read(&mut a, false);
    // Narrow: Actions (Move, Edit, the group's fifth) folded into one button, its menu opened.
    let narrow = [800.0, 700.0, 600.0, 520.0]
        .into_iter()
        .map(|w| egui::vec2(w, 800.0))
        .find(|&size| {
            for _ in 0..6 {
                frame_sized(&ctx, &mut a, vec![], size);
            }
            crate::RibbonGroups::of(&a.ui, quatrelle_engine::Module::People, RibbonTab::Home).is_some_and(|g| g.folded_from <= 4)
        })
        .expect("a width that folds Actions");
    let actions = *drawn_at(&frame_shapes(&ctx, &mut a, vec![], narrow), "Actions").first().expect("the folded Actions");
    click_at(&ctx, &mut a, actions, 1, narrow);
    // The menu's Edit: drawn last, over the panes (the card has an Edit of its own).
    let edit = text_at(&frame_shapes(&ctx, &mut a, vec![], narrow), "Edit").expect("Edit in the folded menu");
    assert!(edit.y > actions.y, "under the folded button: {edit:?}");
    assert!(rests_and_says(&ctx, &mut a, edit, TOO_MANY, narrow), "folded: the reason shows");
    let _ = std::fs::remove_dir_all(dir);
}

/// The card of an Exchange contact group: its Edit greyed as the ribbon's is, saying why; a click
/// opens nothing (it opened Edit contact, which the engine then refused to save).
#[test]
fn a_contact_groups_card_greys_edit_with_its_reason() {
    let (mut a, dir, ctx) = with_exchange_group("greyed-group-card");
    let size = egui::vec2(1320.0, 800.0);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    // The card's Edit: below the ribbon's.
    let edit = *drawn_at(&frame_shapes(&ctx, &mut a, vec![], size), "Edit").last().expect("the card's Edit");
    assert!(edit.y > 160.0, "the card's, not the ribbon's: {edit:?}");
    click_at(&ctx, &mut a, edit, 1, size);
    assert!(a.ui.dialog.is_none(), "nothing opens");
    away(&ctx, &mut a, size);
    assert!(rests_and_says(&ctx, &mut a, edit, TOO_MANY, size), "the card's Edit says why");
    let _ = std::fs::remove_dir_all(dir);
}
