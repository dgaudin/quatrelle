// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the box of a Talk conversation with files, their words, and how they go, then with a time
//! and the clock's menu open, as they are drawn: light and dark, in a narrow window and in Arabic, all
//! of it in the window. With `QUATRELLE_FRAME_PNG` set to a folder, they are painted there.

use super::super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::conversations::TeamsAct;
use crate::conversations::writing::slow;

/// The window once settled, painted as `name` when pictures are asked for: its texts.
fn look(r: &mut Rig, tex: &mut Textures, name: &str) -> Vec<(String, egui::Rect)> {
    let size = (r.size.x as usize, r.size.y as usize);
    for _ in 0..8 {
        frame_with_size(&r.ctx, &mut r.a, tex, vec![], None, size);
    }
    let png = std::env::var_os("QUATRELLE_FRAME_PNG").map(|d| PathBuf::from(d).join(format!("talk-box-{name}.png")));
    let (_, shapes) = frame_with_size(&r.ctx, &mut r.a, tex, vec![], png, size);
    let seen = texts_of(&shapes);
    let out: Vec<_> = seen.iter().filter(|(_, b)| (b.right() > r.size.x + 0.5 || b.left() < -0.5) && b.bottom() > r.size.y / 2.0).collect();
    assert!(out.is_empty(), "{name}: {out:?}");
    seen
}

/// Files held over the window while it says so: the helper that paints a frame has only its events.
struct Held(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl egui::Plugin for Held {
    fn debug_name(&self) -> &'static str {
        "files held over the window"
    }

    fn input_hook(&mut self, _: &egui::Context, input: &mut RawInput) {
        if self.0.load(std::sync::atomic::Ordering::Relaxed) {
            input.hovered_files = vec![egui::HoveredFile::default()];
        }
    }
}

fn scenes(name: &str, size: (f32, f32), dark: bool, language: &str, caption: &str) {
    let mut r = Rig::new(&format!("talk-box-look-{name}"));
    let font = ["/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"];
    r.desk.borrow_mut().font = font.iter().find_map(|f| std::fs::read(f).ok()).filter(|_| language == "ar");
    r.ctx = egui::Context::default();
    r.ctx.enable_accesskit();
    let held = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    r.ctx.add_plugin(Held(held.clone()));
    r.a.ui.fonts_ready = false;
    r.size = egui::vec2(size.0, size.1);
    r.a.ui.dark = Some(dark);
    r.a.ui.language = language.into();
    let mut tex = Textures::default();
    let paths = files(&r.dir, &["devis.pdf", "toit.jpg"]);
    std::fs::File::options().write(true).open(&paths[1]).unwrap().set_len(3 << 20).unwrap();
    look(&mut r, &mut tex, &format!("{name}-0-empty"));
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    r.a.ui.conversations.drafts.get_mut(&r1()).unwrap().text = caption.into();
    r.a.ui.conversations.sendings.silent.insert(r1());
    look(&mut r, &mut tex, &format!("{name}-1-files"));
    // The files on their way, the box free again; the next with a time, and the menu.
    pretend::with(|p| p.parcel = Some((1, 2)));
    let d = r.a.ui.conversations.drafts.get_mut(&r1()).unwrap();
    d.parts.clear();
    d.go = Some(NOW + 86_400);
    r.a.ui.conversations.reading.replying = Some((r1(), "5".into()));
    look(&mut r, &mut tex, &format!("{name}-2-time"));
    click_clock(&mut r, &mut tex);
    look(&mut r, &mut tex, &format!("{name}-3-menu"));
    // With files there the times can't be chosen; and more of them held over the window.
    click_clock(&mut r, &mut tex);
    r.a.ui.conversations.drafts.get_mut(&r1()).unwrap().go = None;
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    click_clock(&mut r, &mut tex);
    look(&mut r, &mut tex, &format!("{name}-4-not-later"));
    click_clock(&mut r, &mut tex);
    held.store(true, std::sync::atomic::Ordering::Relaxed);
    look(&mut r, &mut tex, &format!("{name}-5-held"));
    // A poll there, which notifies.
    held.store(false, std::sync::atomic::Ordering::Relaxed);
    r.a.act(crate::panes::talk::poll::open(&r1(), None, true));
    look(&mut r, &mut tex, &format!("{name}-6-poll"));
    r.a.ui.dialog = None;
    // Files on a share that is long to answer.
    slow::hold(&paths[1]);
    r.a.ui.conversations.drafts.clear();
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    std::thread::sleep(std::time::Duration::from_millis(300));
    look(&mut r, &mut tex, &format!("{name}-7-looking"));
    slow::answer(&paths[1]);
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// A click on the clock's button: its menu opens, or closes.
fn click_clock(r: &mut Rig, tex: &mut Textures) {
    let pos = clock_at(r);
    let press = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for e in [Event::PointerMoved(pos), press(true), press(false)] {
        frame_with_size(&r.ctx, &mut r.a, tex, vec![e], None, (r.size.x as usize, r.size.y as usize));
    }
}

/// The middle of the clock's button, whatever the language.
fn clock_at(r: &mut Rig) -> egui::Pos2 {
    let label = crate::i18n::t("Send later").to_string();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, r.size)), ..Default::default() };
    let a = &mut r.a;
    let mut out = r.ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let b = nodes.iter().find(|(_, n)| n.label() == Some(&label)).and_then(|(_, n)| n.bounds()).unwrap_or_else(|| panic!("{label}"));
    egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
}

#[test]
fn the_box_is_drawn_light_and_dark() {
    scenes("light", (1280.0, 800.0), false, "fr", "Voici le devis et la photo.");
    scenes("dark", (1280.0, 800.0), true, "en", "Here are the quote and the picture.");
}

#[test]
fn the_box_is_drawn_in_a_narrow_window() {
    scenes("narrow", (760.0, 640.0), false, "de", "Hier sind das Angebot und das Foto.");
}

#[test]
fn the_box_is_drawn_in_arabic() {
    scenes("arabic", (1280.0, 800.0), false, "ar", "إليك عرض السعر والصورة.");
}
