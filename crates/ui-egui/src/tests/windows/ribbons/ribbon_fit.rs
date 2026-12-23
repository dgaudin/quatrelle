// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: every tab of every module's ribbon fits the window at 1320 and 1100 points, in
//! English and in French (its names longer), as Outlook's ribbon does: the groups on the right
//! drawn compact, then folded into one button each, nothing left out; and drawn the same from one
//! frame to the next once it fits. Home's Search people box keeps its width there, or in the menu
//! of its group folded. An appointment window's ribbon fits its window the same way.

use quatrelle_engine::Module;

use super::*;
use crate::RibbonTab;

/// Each module, by the name `view.module` takes.
const MODULES: [(Module, &str); 8] = [
    (Module::Mail, "mail"),
    (Module::Calendar, "calendar"),
    (Module::People, "people"),
    (Module::Tasks, "tasks"),
    (Module::Notes, "notes"),
    (Module::Conversations, "conversations"),
    (Module::Talk, "talk"),
    (Module::Webex, "webex"),
];

/// What doesn't fit: each tab of each module, in each language and at each width, the ribbon
/// drawn until it settles, then once more to see it stays so.
#[test]
fn every_tab_of_every_module_fits_1320_and_1100_points_in_english_and_in_french() {
    let (mut a, dir) = app("ribbon-fit-every-tab");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut unfit: Vec<String> = Vec::new();
    for lang in ["en", "fr"] {
        a.ui.language = lang.into();
        for (module, name) in MODULES {
            a.run("view.module", json!({"name": name}));
            // Conversations are Teams' (signed in, in File › Options): shown as its tests show it.
            if matches!(module, Module::Conversations | Module::Talk | Module::Webex) {
                a.session.module = module;
            }
            for &(tab, _) in crate::app::tabs_of(module) {
                // The Search tab is shown while the module is searched.
                if tab == RibbonTab::Search {
                    search(&mut a, module, true);
                }
                for width in [1320.0, 1100.0] {
                    a.ui.tab = tab;
                    let size = egui::vec2(width, 800.0);
                    for _ in 0..4 {
                        frame_sized(&ctx, &mut a, vec![], size);
                    }
                    assert_eq!(a.ui.tab, tab, "{lang}: {module:?} › {tab:?} shown");
                    let f = crate::RibbonGroups::of(&a.ui, module, tab).cloned().unwrap_or_default();
                    if f.overflow > 0.5 {
                        unfit.push(format!("{lang}: {module:?} › {tab:?} at {width}: {:.0} points past the window ({f:?})", f.overflow));
                    }
                    frame_sized(&ctx, &mut a, vec![], size);
                    if !crate::RibbonGroups::of(&a.ui, module, tab).is_some_and(|g| g.draws_as(&f, f.columns.len())) {
                        unfit.push(format!("{lang}: {module:?} › {tab:?} at {width}: not steady"));
                    }
                    // A tab with no group has nothing to fit.
                    if !f.columns.is_empty() && (f.compact_from == 0 || f.folded_from == 0) {
                        unfit.push(format!("{lang}: {module:?} › {tab:?} at {width}: its first group changed ({f:?})"));
                    }
                    if tab == RibbonTab::Home && FINDS.contains(&module) {
                        match search_people_box(&ctx, &mut a, size) {
                            Some(r) if r.width() >= FIND_BOX_MIN && r.right() <= width => {}
                            other => unfit.push(format!("{lang}: {module:?} › Home at {width}: Search people's box {other:?}")),
                        }
                    }
                }
                if tab == RibbonTab::Search {
                    search(&mut a, module, false);
                }
            }
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
    assert!(unfit.is_empty(), "{}", unfit.join("\n"));
}

/// An appointment window's ribbon fits the window at the width it opens at (920 points), a
/// meeting with its Attendees' buttons, in English and in French: its last groups drawn compact,
/// then folded, as the main window's (Private went past the window's right edge, cut).
#[test]
fn the_meeting_windows_ribbon_fits_its_window() {
    let (mut a, dir) = app("ribbon-fit-meeting");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let size = egui::vec2(1280.0, 800.0);
    let mut unfit: Vec<String> = Vec::new();
    for lang in ["en", "fr"] {
        a.ui.language = lang.into();
        a.ui.dialog = Some(Dialog::new_event(&a.session, Some(NOW + 2 * 3600)));
        frame_sized(&ctx, &mut a, vec![], size);
        if let Some((_, f)) = a.ui.event_windows.last_mut() {
            f.inviting = true;
            f.guests = "zoe@studio.example".into();
        }
        for _ in 0..8 {
            frame_sized(&ctx, &mut a, vec![], size);
        }
        let nodes = told(&ctx, &mut a, size);
        let Some(notes) = nodes.iter().find(|n| n.placeholder() == Some(tl!("Notes"))).and_then(bounds) else {
            unfit.push(format!("{lang}: no window drawn"));
            continue;
        };
        // The last of the ribbon: Private, or its group's button once folded.
        let last = [tl!("Private"), tl!("Tags")].into_iter().find_map(|l| nodes.iter().filter(|n| n.label() == Some(l)).find_map(bounds));
        match last {
            Some(r) if r.right() <= notes.right() + 1.0 => {}
            other => unfit.push(format!("{lang}: the ribbon's last button at {other:?}, the window's content ends at {}", notes.right())),
        }
        a.ui.event_windows.clear();
        frame_sized(&ctx, &mut a, vec![], size);
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
    assert!(unfit.is_empty(), "{}", unfit.join("\n"));
}

/// The modules whose Home tab has Find › Search people.
const FINDS: [Module; 4] = [Module::Mail, Module::Calendar, Module::People, Module::Tasks];

/// How wide Search people's box is at least (it was squeezed to 24 points, its hint a "…").
const FIND_BOX_MIN: f32 = 149.5;

/// A frame drawn now, and what a screen reader is told of it.
fn told(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<egui::accesskit::Node> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    out.platform_output.accesskit_update.map(|u| u.nodes.into_iter().map(|(_, n)| n).collect()).unwrap_or_default()
}

fn bounds(n: &egui::accesskit::Node) -> Option<egui::Rect> {
    n.bounds().map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)))
}

/// Where Search people's box is drawn on Home (a box to type in, its hint its placeholder): in
/// the ribbon, or, its group folded, in the menu the group's button opens (closed again after).
fn search_people_box(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Option<egui::Rect> {
    let hint = tl!("Search people");
    let find = |nodes: &[egui::accesskit::Node]| nodes.iter().find(|n| n.placeholder() == Some(hint)).and_then(bounds);
    let nodes = told(ctx, a, size);
    if let Some(r) = find(&nodes) {
        return Some(r);
    }
    // Folded: its group's button, on the ribbon's row. A button only: in French the message
    // search's box is labelled like "Find" too ("Rechercher"), and it sits higher.
    let button = nodes
        .iter()
        .filter(|n| n.role() == egui::accesskit::Role::Button && n.label() == Some(tl!("Find")))
        .filter_map(bounds)
        .find(|r| r.top() < 200.0)?;
    click_at(ctx, a, button.center(), 1, size);
    let found = find(&told(ctx, a, size));
    frame_sized(ctx, a, vec![key(Key::Escape, Modifiers::NONE)], size);
    frame_sized(ctx, a, vec![], size);
    found
}

/// The module searched (`on`), or its search closed.
fn search(a: &mut MailApp, module: Module, on: bool) {
    let words = if on { "plan" } else { "" };
    match module {
        Module::Mail if on => a.run("search.run", json!({"query": words})),
        Module::Mail => a.run("search.clear", json!({})),
        Module::Calendar => a.ui.cal_search.query = words.into(),
        Module::People => a.ui.people_query = words.into(),
        Module::Tasks => a.ui.tasks.query = words.into(),
        Module::Notes | Module::Conversations | Module::Talk | Module::Webex => {}
    }
}
