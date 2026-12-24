// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the ribbon of a message being written in the room it has — the reading pane's in a
//! usual window, a narrow one, a window of its own — in every language: no group is cut nor out of
//! sight, each is large, compact or a button that opens it, the text's own the last to go; and a
//! button in a folded group does what it does.

use super::*;
use crate::rich_edit::{ComposeTab, fit_id};
use crate::widgets::{Look, Looks};

const TABS: [ComposeTab; 5] = [ComposeTab::Message, ComposeTab::Insert, ComposeTab::Options, ComposeTab::FormatText, ComposeTab::Review];

fn writing(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@studio.example", "subject": "Plan", "body": "Hello"}));
    (a, dir, ctx)
}

/// The tab drawn in a window this wide until it settles; how its groups are drawn.
fn settled(ctx: &egui::Context, a: &mut MailApp, tab: ComposeTab, width: f32) -> Looks {
    let mut was = None;
    for i in 0..12 {
        if let Some(ed) = a.ui.editor.as_mut() {
            ed.tab = tab;
        }
        frame_sized(ctx, a, vec![], egui::vec2(width, 820.0));
        let id = a.session.compose.as_ref().unwrap().id;
        let now = ctx.data(|d| d.get_temp::<Looks>(fit_id(id, tab)));
        if i > 1
            && now == was
            && let Some(l) = now
        {
            return l;
        }
        was = now;
    }
    panic!("{tab:?} at {width}: never settles, {was:?}");
}

/// Whatever the language, from a narrow window to a wide one: every group is in sight (under some
/// three hundred points of ribbon, not even its groups' buttons fit, and the row scrolls), and at the width Quatrelle opens at the text's buttons are still there to press.
#[test]
fn nothing_of_the_ribbon_is_cut_in_any_language() {
    let (mut a, dir, ctx) = writing("compose-ribbon-fit");
    let mut bad = Vec::new();
    for lang in crate::i18n::Lang::all().map(|l| l.code()).collect::<Vec<_>>() {
        a.ui.language = lang.into();
        for tab in TABS {
            for width in [1100.0, 1320.0, 1600.0, 2800.0] {
                let l = settled(&ctx, &mut a, tab, width);
                // The message isn't wider than its pane, nor its pane than the window.
                let pane = a.ui.compose_area.unwrap().1;
                if pane.right() > width + 0.5 {
                    bad.push(format!("{lang}: {tab:?} at {width}: the message goes to {}", pane.right()));
                }
                if l.overflow > 0.0 {
                    bad.push(format!("{lang}: {tab:?} at {width}: {} too wide, {:?}", l.overflow, l.groups));
                }
                if tab == ComposeTab::Message && width >= 1320.0 && l.groups.get(1) == Some(&Look::Folded) {
                    bad.push(format!("{lang}: at {width} the text's buttons are folded: {:?}", l.groups));
                }
                if width > 2000.0 && l.groups.iter().any(|g| *g != Look::Large) {
                    bad.push(format!("{lang}: {tab:?}: room for all of it, {:?}", l.groups));
                }
            }
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A folded group opens on its buttons, and one pressed there does what it does, the message left
/// as it was otherwise.
#[test]
fn a_folded_groups_buttons_work() {
    let (mut a, dir, ctx) = writing("compose-ribbon-folded");
    let size = egui::vec2(1320.0, 820.0);
    let l = settled(&ctx, &mut a, ComposeTab::Message, size.x);
    assert_eq!(l.groups.last(), Some(&Look::Folded), "{l:?}");
    let at = settled_text_at(&ctx, &mut a, "Tags", size).expect("its button");
    click_at(&ctx, &mut a, at, 1, size);
    let at = settled_text_at(&ctx, &mut a, "High importance", size).or_else(|| settled_text_at(&ctx, &mut a, "High\nimportance", size));
    click_at(&ctx, &mut a, at.expect("in the menu it opens"), 1, size);
    let c = a.session.compose.as_ref().unwrap();
    assert_eq!((c.importance, c.body.as_str()), (1, "Hello"));
    let _ = std::fs::remove_dir_all(dir);
}
