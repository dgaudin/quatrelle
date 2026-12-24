// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Focused and Other in a message's right-click menu: the message alone where its
//! mailbox sorts its mail, its sender always anywhere.

use super::*;

/// Which of the two entries a message's menu has, (it alone, its sender always), with the list
/// split in two or not, in a Microsoft 365 mailbox seen to sort its mail or elsewhere.
fn offered(name: &str, split: bool, sorted_there: bool) -> (bool, bool) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    a.run("view.focused", json!({"on": split}));
    if sorted_there {
        let of = a.session.list.first().map(|m| m.key.account.clone()).unwrap();
        for x in a.session.accounts.iter_mut().filter(|x| x.config.id == of) {
            x.config.graph = Some(quatrelle_engine::model::GRAPH_URL.into());
        }
        a.session.prefs.server_sorted.insert(of);
    }
    right_click_first(&ctx, &mut a);
    assert!(settled_text_at(&ctx, &mut a, "Create rule…", SIZE).is_some(), "the menu is open");
    let has = ["Move to Other", "Always move to Other"].map(|l| settled_text_at(&ctx, &mut a, l, SIZE).is_some());
    let _ = std::fs::remove_dir_all(dir);
    (has[0], has[1])
}

/// The menu of a message in Focused offers its sender for good; the message alone too once its
/// Microsoft 365 mailbox is seen to sort its mail. With one list, neither.
#[test]
fn the_menu_moves_a_message_alone_where_its_mailbox_sorts() {
    assert_eq!(offered("focused-menu-one", false, false), (false, false));
    assert_eq!(offered("focused-menu-here", true, false), (false, true));
    assert_eq!(offered("focused-menu-there", true, true), (true, true));
}

/// The menu in French and in Arabic, in a narrow window, light and dark: both entries are whole
/// inside it. With `QUATRELLE_FRAME_PNG` set to a folder, each is painted there.
#[test]
fn the_menus_entries_fit_a_narrow_window_in_either_direction() {
    use super::super::list::follow_up::{Textures, frame_with_size};
    const NARROW: (usize, usize) = (760, 900);
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (code, dark) in [("fr", false), ("fr", true), ("ar", false), ("ar", true)] {
        let (mut a, dir) = app(&format!("focused-menu-{code}-{dark}"));
        let (ctx, mut tex) = (egui::Context::default(), Textures::default());
        a.ui.language = code.into();
        a.ui.dark = Some(dark);
        a.run("view.focused", json!({"on": true}));
        let of = a.session.list.first().map(|m| m.key.account.clone()).unwrap();
        for x in a.session.accounts.iter_mut().filter(|x| x.config.id == of) {
            x.config.graph = Some(quatrelle_engine::model::GRAPH_URL.into());
        }
        a.session.prefs.server_sorted.insert(of);
        let name = a.session.list.first().map(|m| m.from.name.clone()).unwrap();
        let mut shapes = Vec::new();
        for _ in 0..12 {
            shapes = frame_with_size(&ctx, &mut a, &mut tex, vec![], None, NARROW).1;
        }
        let row = text_at(&shapes, &name).expect("the first message's row");
        let press = |pressed| Event::PointerButton { pos: row, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(row)], vec![press(true)], vec![press(false)]] {
            frame_with_size(&ctx, &mut a, &mut tex, events, None, NARROW);
        }
        for _ in 0..12 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, NARROW);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("focused-menu-{code}-{}.png", if dark { "dark" } else { "light" })));
        let shapes = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, NARROW).1;
        let wanted = [tl!("Move to Other"), tl!("Always move to Other")].map(|s| s.to_string());
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(NARROW.0 as f32, NARROW.1 as f32));
        for label in &wanted {
            let at = shapes.iter().find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.galley.rect.translate(t.pos.to_vec2())),
                _ => None,
            });
            assert!(at.is_some_and(|r| window.contains_rect(r)), "{code}: {label} at {at:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
