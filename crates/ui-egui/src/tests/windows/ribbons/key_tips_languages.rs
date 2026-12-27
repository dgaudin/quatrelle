// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: in each of the 14 languages, every button of every tab of every ribbon (the main
//! window's in each module, a message's window's, a message being written's) has a letter of its
//! own, in A to Z, none the start of another's; folded groups' too, and the same at any width.

use quatrelle_engine::Module;

use super::*;
use crate::RibbonTab;
use crate::app::{key_tips, tabs_of};

const MODULES: [Module; 8] =
    [Module::Mail, Module::Calendar, Module::People, Module::Tasks, Module::Notes, Module::Conversations, Module::Talk, Module::Webex];

const WIDE: egui::Vec2 = egui::vec2(2600.0, 900.0);
const NARROW: egui::Vec2 = egui::vec2(1000.0, 900.0);
/// Where groups fold whatever the fonts installed.
const NARROWER: egui::Vec2 = egui::vec2(800.0, 900.0);

fn draw(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>, size: egui::Vec2) {
    frame_sized(ctx, a, events, size);
}

fn type_code(ctx: &egui::Context, a: &mut MailApp, code: &str, size: egui::Vec2) {
    let events = code.chars().map(|c| key(Key::from_name(&c.to_string()).unwrap(), Modifiers::NONE)).collect();
    draw(ctx, a, events, size);
    for _ in 0..3 {
        draw(ctx, a, vec![], size);
    }
}

/// What's wrong with the letters shown now: one missing on a button drawn in `within` (whatever
/// it is: found by where it is, not by its name), or not a keyboard's, or the start of another.
fn wrong(ctx: &egui::Context, within: egui::Rect, layer: egui::LayerId) -> Vec<String> {
    let Some(shown) = key_tips::on_screen(ctx) else { return vec!["no letters".into()] };
    let mut out = Vec::new();
    let rects: Vec<egui::Rect> = ctx.viewport(|v| {
        let all = v.prev_pass.widgets.get_layer(layer);
        all.filter(|w| w.sense.senses_click() && w.visible && within.contains(w.rect.center()) && w.interact_rect.is_positive())
            .map(|w| w.rect)
            .collect()
    });
    // (A narrow ribbon's scroll bar, along its foot, is no button.)
    for r in rects.iter().filter(|r| r.height() > 8.0) {
        if !shown.iter().any(|(_, _, at, _)| at.center().distance(r.center()) < 1.0) {
            out.push(format!("no letter on the button at {r:?}"));
        }
    }
    let codes = key_tips::given(ctx);
    for (i, (name, code)) in codes.iter().enumerate() {
        if !code.chars().all(|c| c.is_ascii_uppercase()) {
            out.push(format!("{name}: {code}"));
        }
        for (j, (other, longer)) in codes.iter().enumerate() {
            if i != j && longer.starts_with(code.as_str()) {
                out.push(format!("{name}: {code}, and {other}: {longer}"));
            }
        }
    }
    out
}

fn search(a: &mut MailApp, module: Module, on: bool) {
    let words = if on { "plan" } else { "" };
    match module {
        Module::Mail if on => a.run("search.run", json!({"query": words})),
        Module::Mail => a.run("search.clear", json!({})),
        Module::Calendar => a.ui.cal_search.query = words.into(),
        Module::People => a.ui.people_query = words.into(),
        Module::Tasks => a.ui.tasks.query = words.into(),
        _ => {}
    }
}

/// The main window's ribbon in `langs`: every tab of every module, wide then narrow.
fn main_window(name: &str, langs: &[&str]) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    let mut bad: Vec<String> = Vec::new();
    for lang in langs {
        a.ui.language = (*lang).into();
        for module in MODULES {
            a.session.module = module;
            for &(tab, label) in tabs_of(module) {
                if tab == RibbonTab::Search {
                    search(&mut a, module, true);
                }
                let mut at_width: Vec<Vec<(String, String)>> = Vec::new();
                for size in [WIDE, NARROW, NARROWER] {
                    a.ui.tab = tab;
                    for _ in 0..3 {
                        draw(&ctx, &mut a, vec![], size);
                    }
                    let place = format!("{lang}: {module:?} › {tab:?} at {}", size.x);
                    draw(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)], size);
                    let tabs = a.ui.ribbon_tabs_rect.unwrap();
                    bad.extend(wrong(&ctx, tabs, egui::LayerId::background()).into_iter().map(|w| format!("{place}, tabs: {w}")));
                    let shown = key_tips::on_screen(&ctx).unwrap_or_default();
                    let Some((_, code, ..)) = shown.iter().find(|(n, ..)| n == tl!(label)) else {
                        bad.push(format!("{place}: no letter for the tab"));
                        continue;
                    };
                    type_code(&ctx, &mut a, code, size);
                    assert_eq!(a.ui.tab, tab, "{place}");
                    let mut row = a.ui.ribbon_panel_rect.unwrap();
                    row.min.y = tabs.bottom() + 2.0;
                    // A tab may have no button at all.
                    if key_tips::on_screen(&ctx).is_some_and(|s| !s.is_empty()) {
                        bad.extend(wrong(&ctx, row, egui::LayerId::background()).into_iter().map(|w| format!("{place}: {w}")));
                        at_width.push(key_tips::given(&ctx));
                    }
                    draw(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], size);
                    draw(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], size);
                    assert!(key_tips::on_screen(&ctx).is_none(), "{place}: Escape twice is out");
                }
                // Wide or narrow, a button keeps its letters. A folded group's own come besides,
                // under a name another button may have (in Chinese, Theme's is that of Subject).
                if let Some((wide, narrower)) = at_width.split_first() {
                    for (narrow, given) in narrower.iter().flat_map(|n| wide.iter().map(move |g| (n, g))) {
                        if !narrow.contains(given) {
                            let (name, code) = given;
                            let then: Vec<&String> = narrow.iter().filter(|(n, _)| n == name).map(|(_, c)| c).collect();
                            bad.push(format!("{lang}: {module:?} › {tab:?}: {name} is {code}, then {then:?}"));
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
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn every_button_has_its_letter_in_english_french_and_german() {
    main_window("tips-en-fr-de", &["en", "fr", "de"]);
}
#[test]
fn every_button_has_its_letter_in_spanish_italian_dutch_and_portuguese() {
    main_window("tips-es-it-nl-pt", &["es", "it", "nl", "pt-br"]);
}
#[test]
fn every_button_has_its_letter_in_japanese_chinese_and_korean() {
    main_window("tips-ja-zh-ko", &["ja", "zh-hans", "zh-hant", "ko"]);
}
#[test]
fn every_button_has_its_letter_in_arabic_hebrew_and_russian() {
    main_window("tips-ar-he-ru", &["ar", "he", "ru"]);
}

/// The languages tested are all there are.
#[test]
fn no_language_is_left_out() {
    let tested = ["en", "fr", "de", "es", "it", "nl", "pt-br", "ja", "zh-hans", "zh-hant", "ko", "ar", "he", "ru"];
    assert!(crate::i18n::Lang::all().all(|l| tested.contains(&l.code())), "a new language: name it above");
}

/// A message's own window, in every language: every button of its Message tab.
#[test]
fn a_message_s_window_has_a_letter_on_every_button_in_every_language() {
    let (mut a, dir) = app("tips-message");
    let ctx = egui::Context::default();
    draw(&ctx, &mut a, vec![], WIDE);
    let k = a.session.list[0].key.clone();
    a.show_message_page(&k.to_id());
    let mut bad = Vec::new();
    for lang in crate::i18n::Lang::all().map(|l| l.code()).collect::<Vec<_>>() {
        a.ui.language = lang.into();
        for _ in 0..3 {
            draw(&ctx, &mut a, vec![], WIDE);
        }
        draw(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)], WIDE);
        let shown = key_tips::on_screen(&ctx).unwrap_or_default();
        assert!(shown.iter().any(|(n, ..)| n == tl!("File")), "{lang}: File and Message: {shown:?}");
        let Some((_, code, tab, _)) = shown.iter().find(|(n, ..)| n == tl!("Message")).cloned() else {
            bad.push(format!("{lang}: no letter for its tab"));
            continue;
        };
        type_code(&ctx, &mut a, &code, WIDE);
        assert!(key_tips::on_screen(&ctx).is_some_and(|s| s.len() > 10), "{lang}: its buttons' letters");
        let row = egui::Rect::from_min_max(egui::pos2(0.0, tab.bottom() + 4.0), egui::pos2(WIDE.x, tab.bottom() + 80.0));
        bad.extend(wrong(&ctx, row, egui::LayerId::background()).into_iter().map(|w| format!("{lang}: {w}")));
        draw(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)], WIDE);
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The tabs of a message being written, in every language: in a wide window, and in the reading pane
/// of a usual one, some of its groups folded, where each button keeps its letters.
#[test]
fn a_message_being_written_has_a_letter_on_every_button_in_every_language() {
    let (mut a, dir) = app("tips-compose");
    let ctx = egui::Context::default();
    // Nothing beside the message, so what's in its ribbon's row is the ribbon's.
    a.run("view.todoBar", json!({"calendar": false, "people": false, "tasks": false}));
    a.run("mail.new", json!({}));
    let mut bad = Vec::new();
    for lang in crate::i18n::Lang::all().map(|l| l.code()).collect::<Vec<_>>() {
        a.ui.language = lang.into();
        let usual = egui::vec2(1320.0, 900.0);
        let mut wide_codes: Vec<(String, String)> = Vec::new();
        for (label, size) in ["Message", "Insert", "Options", "Format Text", "Review"].into_iter().flat_map(|l| [(l, WIDE), (l, usual)]) {
            let narrow = size == usual;
            for _ in 0..3 {
                draw(&ctx, &mut a, vec![], size);
            }
            draw(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)], size);
            let shown = key_tips::on_screen(&ctx).unwrap_or_default();
            let Some((_, code, tab, _)) = shown.iter().find(|(n, ..)| n == tl!(label)).cloned() else {
                bad.push(format!("{lang}: no letter for {label}"));
                continue;
            };
            type_code(&ctx, &mut a, &code, size);
            // (Its groups folding as the tab opens.)
            for _ in 0..3 {
                draw(&ctx, &mut a, vec![], size);
            }
            // The row under the tabs: its large buttons and the small ones on two rows.
            // (The panes beside it, on either side by the language, aren't its.)
            let pane = a.ui.compose_area.unwrap().1;
            let row = egui::Rect::from_min_max(egui::pos2(pane.left(), tab.bottom() + 2.0), egui::pos2(pane.right(), tab.bottom() + 80.0));
            bad.extend(wrong(&ctx, row, egui::LayerId::background()).into_iter().map(|w| format!("{lang}: {label} at {}: {w}", size.x)));
            let codes = key_tips::given(&ctx);
            if narrow {
                let moved = wide_codes.iter().filter(|x| !codes.contains(x));
                bad.extend(moved.map(|(name, code)| format!("{lang}: {label}: {name} is no longer {code}")));
            }
            wide_codes = codes;
            draw(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)], size);
            assert!(key_tips::on_screen(&ctx).is_none(), "F10 again is out");
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
