// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the ribbon's letters as drawn, light and dark, in a narrow window, from right to
//! left and over a message being written; the list of shortcuts, Go to folder and the pane F6 went
//! to. With `QUATRELLE_FRAME_PNG` set to a folder, each is painted there.

use super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::app::key_tips;

type Size = (usize, usize);

struct Scene {
    a: MailApp,
    ctx: egui::Context,
    tex: Textures,
    size: Size,
}

impl Scene {
    fn frames(&mut self, events: Vec<Event>) {
        frame_with_size(&self.ctx, &mut self.a, &mut self.tex, events, None, self.size);
        for _ in 0..5 {
            frame_with_size(&self.ctx, &mut self.a, &mut self.tex, vec![], None, self.size);
        }
    }

    fn press(&mut self, k: Key, m: Modifiers) {
        self.frames(vec![key(k, m)]);
    }

    /// The letters of `name`, typed.
    fn go(&mut self, name: &str) {
        let shown = key_tips::on_screen(&self.ctx).unwrap_or_default();
        let code = shown.iter().find(|(n, ..)| n == name).map(|(_, c, ..)| c.clone()).unwrap_or_else(|| panic!("{name} in {shown:?}"));
        self.frames(code.chars().map(|c| key(Key::from_name(&c.to_string()).unwrap(), Modifiers::NONE)).collect());
    }

    /// Painted as `name` when pictures are asked for; every text drawn above the window (a
    /// letter's) is whole in it.
    fn picture(&mut self, name: &str) {
        let png = std::env::var_os("QUATRELLE_FRAME_PNG").map(|d| std::path::PathBuf::from(d).join(format!("keys-{name}.png")));
        let codes: Vec<String> = key_tips::given(&self.ctx).into_iter().map(|(_, c)| c).collect();
        let (_, shapes) = frame_with_size(&self.ctx, &mut self.a, &mut self.tex, vec![], png, self.size);
        for s in &shapes {
            if let egui::Shape::Text(t) = s
                && codes.iter().any(|c| c == t.galley.text())
                && t.galley.job.sections.first().is_some_and(|x| x.format.font_id.size == key_tips::SIZE)
            {
                let right = t.pos.x + t.galley.size().x;
                assert!(t.pos.x >= 0.0 && right <= self.size.0 as f32, "{name}: {} at {:?}", t.galley.text(), t.pos);
            }
        }
    }
}

fn scene(name: &str, size: Size) -> (Scene, std::path::PathBuf) {
    let (a, dir) = app(name);
    let mut s = Scene { a, ctx: egui::Context::default(), tex: Textures::default(), size };
    s.frames(vec![]);
    (s, dir)
}

#[test]
fn the_letters_are_whole_in_the_window() {
    for (name, lang, dark, size) in [
        ("light", "en", false, (1280, 800)),
        ("dark", "fr", true, (1280, 800)),
        ("arabic", "ar", false, (1280, 800)),
        ("narrow", "de", true, (640, 700)),
    ] {
        let (mut s, dir) = scene(&format!("drawn-{name}"), size);
        s.a.ui.dark = Some(dark);
        s.a.ui.language = lang.into();
        s.frames(vec![]);
        s.press(Key::F10, Modifiers::NONE);
        s.picture(&format!("{name}-tabs"));
        s.go(tl!("Home"));
        assert!(key_tips::on_screen(&s.ctx).is_some_and(|l| l.len() > 3), "{name}");
        s.picture(&format!("{name}-home"));
        s.press(Key::F10, Modifiers::NONE);
        s.a.session.prefs.new_mail_window = false;
        // (A window of 640 has no room for the pane it's written in.)
        s.size.0 = s.size.0.max(1000);
        s.a.run("mail.new", json!({}));
        s.frames(vec![]);
        s.press(Key::F10, Modifiers::NONE);
        s.go(tl!("Format Text"));
        s.picture(&format!("{name}-compose"));
        let _ = std::fs::remove_dir_all(dir);
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

#[test]
fn the_lists_and_the_pane_gone_to_are_drawn() {
    for (name, lang, dark) in [("light", "fr", false), ("dark", "he", true)] {
        let (mut s, dir) = scene(&format!("drawn-lists-{name}"), (1280, 800));
        s.a.ui.dark = Some(dark);
        s.a.ui.language = lang.into();
        s.frames(vec![]);
        for pane in ["reading", "next", "folders"] {
            s.press(Key::F6, Modifiers::NONE);
            s.picture(&format!("{name}-f6-{pane}"));
        }
        s.press(Key::Y, Modifiers::COMMAND);
        assert!(s.a.ui.dialog.is_some(), "Go to folder");
        s.picture(&format!("{name}-go-to"));
        let list = crate::dialogs::ShortcutList::new(&s.a.session, &s.a.ui.keymap);
        s.a.ui.dialog = Some(crate::Dialog::Shortcuts(Box::new(list)));
        s.frames(vec![]);
        s.picture(&format!("{name}-shortcuts"));
        let _ = std::fs::remove_dir_all(dir);
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
