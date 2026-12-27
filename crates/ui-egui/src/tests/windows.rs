// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: windows of their own, where they open, fonts and the browser.

use super::*;

mod agents;
mod defaults;
mod dialog_keys;
mod event_changed;
mod greyed_reasons;
mod guard;
mod item_windows;
mod mail_work;
mod narrow;
mod pane_sizes;
mod reminder_buttons;
mod ribbons;
pub(super) use ribbons::main_ribbon;
pub(in crate::tests) mod sample_chats;
mod theme;
mod title_bar;
mod zoom;

#[test]
fn in_the_browser_a_popped_out_message_opens_in_a_window_of_its_own() {
    let (a, dir) = app("tabs");
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut a = MailApp::new(a.session, Box::new(NullBackend), Box::new(PageServices(opened.clone())));
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let k = a.session.list[0].key.clone();
    a.run("message.popOut", json!({"key": k.to_id()}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(*opened.borrow(), [k.to_id()], "a browser window, not one drawn in the page");
    assert!(a.session.windows.is_empty());
    // The new window shows only that message; done with, it closes.
    let mut tab = MailApp::new(a.session, Box::new(NullBackend), Box::new(PageServices(opened.clone())));
    tab.show_message_page(&k.to_id());
    frame(&ctx, &mut tab, vec![]);
    assert_eq!(tab.ui.page_message.as_ref(), Some(&k));
    assert_eq!(tab.session.windows.len(), 1, "shown in place, not opened again");
    tab.act(crate::Action::Run("message.closeWindow", json!({"key": k.to_id()})));
    frame(&ctx, &mut tab, vec![]);
    assert_eq!(opened.borrow().last().map(String::as_str), Some("closed"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn double_clicked_mail_opens_in_its_own_window() {
    let (mut a, dir) = app("windows");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let k = a.session.list[0].key.clone();
    a.run("message.popOut", json!({"key": k.to_id()}));
    // Without a native backend the window is drawn inside the main one.
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.windows.len(), 1);
    // Its toolbar acts on its own message: Reply opens the reply in the main window and closes it.
    a.act(crate::Action::Open(k.clone()));
    a.act(crate::Action::Run("mail.reply", json!({})));
    a.act(crate::Action::Run("message.closeWindow", json!({"key": k.to_id()})));
    assert!(a.session.compose.is_some() && a.session.windows.is_empty());
    // Escape closes a window.
    a.run("compose.discard", json!({}));
    a.run("message.popOut", json!({"key": k.to_id()}));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.windows.is_empty(), "Escape closes the window");
    let _ = std::fs::remove_dir_all(dir);
}

/// A message's own window: its attachment buttons work on its message, not the one in the
/// reading pane (they used to act on the reading pane's, and fail).
#[test]
fn a_message_windows_attachments_are_its_own() {
    let (mut a, dir) = app("window-attachments");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.services = Box::new(Recorder(Default::default()));
    a.ui.can_drag_out = true;
    // The reading pane shows a message without attachments; a window, one with.
    let plain = a.session.list.iter().find(|m| !m.has_attachments).map(|m| m.key.clone()).unwrap();
    let with = a.session.list.iter().find(|m| m.has_attachments).map(|m| m.key.clone()).unwrap();
    a.run("message.popOut", json!({"key": with.to_id()}));
    a.run("list.open", json!({"key": plain.to_id()}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(plain.clone()));
    let w = a.session.windows.iter().find(|w| w.key == with).cloned().expect("the window");
    let index = w.parsed.as_ref().and_then(|p| p.attachments.first()).map(|x| x.index).unwrap();
    a.act(crate::Action::InWindow(with.clone(), Box::new(crate::Action::DragOut(index))));
    let path = a.take_drag_out().expect("the window's attachment, as a file");
    let name = w.parsed.as_ref().and_then(|p| p.attachments.first()).map(|x| x.name.clone()).unwrap();
    assert!(path.is_file() && path.file_name().is_some_and(|n| n.to_string_lossy() == name), "{path:?}");
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(plain), "the reading pane is as it was");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn in_the_browser_files_download_and_attachments_come_from_the_picker() {
    let store = Store::memory();
    sample::seed_if_empty(&store, NOW).unwrap();
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    let web = WebLike::default();
    let (downloads, asked) = (web.downloads.clone(), web.asked.clone());
    let mut a = MailApp::new(s, Box::new(NullBackend), Box::new(web));
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let key = a.session.list.iter().find(|m| m.has_attachments).map(|m| m.key.clone()).unwrap();
    a.session.open_message(&key);
    frame(&ctx, &mut a, vec![]);
    let first =
        a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).and_then(|p| p.attachments.iter().find(|x| !x.inline)).map(|x| x.index).unwrap();
    for act in [crate::Action::SaveMessage, crate::Action::ExportPdf, crate::Action::SaveAttachment(first), crate::Action::SaveAll] {
        a.act(act);
    }
    let got = downloads.borrow().clone();
    assert!(got.len() >= 4, "{got:?}");
    assert!(got[0].0.ends_with(".eml") && got[1].0.ends_with(".pdf") && got.iter().all(|(_, n)| *n > 0), "{got:?}");
    // Save As from the list: the messages selected, each downloaded under its subject.
    let other = a.session.list.iter().find(|m| m.key != key).map(|m| m.key.clone()).unwrap();
    a.session.selection = vec![key.clone(), other];
    let before = downloads.borrow().len();
    a.act(crate::Action::SaveSelected);
    let got = downloads.borrow().clone();
    assert_eq!(got.len(), before + 2, "{got:?}");
    assert!(got[before..].iter().all(|(name, n)| name.ends_with(".eml") && *n > 0), "{got:?}");

    // Only JMAP accounts: the form asks for the session address, and nothing else is accepted.
    a.session.jmap_only = true;
    a.ui.dialog = Some(Dialog::add_account_with("zoe@fastmail.example", false));
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(&a.ui.dialog, Some(Dialog::AddAccount(f)) if f.jmap && f.advanced));
    a.ui.dialog = None;
    assert!(a.session.run("account.add", &json!({"email": "zoe@example.com", "password": "pw", "imapHost": "imap.example.com"})).is_err());

    a.run("mail.new", json!({}));
    a.act(crate::Action::AttachFiles);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(asked.borrow().as_slice(), ["attach"]);
    assert!(a.session.compose.as_ref().is_some_and(|c| c.attachments.iter().any(|x| x.name == "notes.txt")));
}

#[test]
fn new_mail_writes_in_its_own_window_and_replies_pop_out() {
    let (mut a, dir) = app("compose-window");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.compose.as_ref().is_some_and(|c| c.window));
    a.run("compose.update", json!({"to": "zoe@studio.example", "subject": "Poster sizes"}));
    frame(&ctx, &mut a, vec![]);
    // Back into the reading pane, out again, then the window closes into Drafts.
    a.act(crate::Action::Run("compose.popIn", json!({})));
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Run("compose.popOut", json!({})));
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Run("compose.close", json!({})));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.compose.is_none());
    a.run("folder.open", json!({"account": "sample", "folder": "Drafts"}));
    assert!(a.session.list.iter().any(|m| m.subject == "Poster sizes"));
    // A reply starts inline, with the original under a rule.
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let k = a.session.list.first().map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": k.to_id()}));
    a.run("mail.reply", json!({}));
    frame(&ctx, &mut a, vec![]);
    let c = a.session.compose.as_ref().unwrap();
    assert!(!c.window && c.body.contains("\nSent: "));
    // In French, the original's header is written in French.
    a.run("compose.discard", json!({}));
    a.ui.language = "fr".into();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.reply", json!({}));
    let c = a.session.compose.as_ref().unwrap();
    assert!(c.body.contains("\nDe : ") && c.body.contains("\nEnvoyé : ") && c.body.contains("\nObjet : "), "{}", c.body);
    // Another message read: the reading pane shows it (a reply left as it came goes).
    let other = a.session.list.get(1).map(|m| m.key.clone()).unwrap();
    a.act(crate::Action::Open(other.clone()));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.compose.is_none() && a.session.reading.as_ref().is_some_and(|r| r.key == other));
    let _ = std::fs::remove_dir_all(dir);
}

/// Fonts built in from craft-fonts (`CRAFT_FONTS_DIR`) are the last fallbacks, with their
/// licences; without them nothing changes.
#[test]
fn craft_fonts_are_the_last_fallbacks() {
    let ctx = egui::Context::default();
    // (Not install_fonts: that notes the main font's coverage, which other tests share.)
    let mut defs = egui::FontDefinitions::default();
    crate::theme::add_craft_fallbacks(&mut defs);
    ctx.set_fonts(defs);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let fonts = crate::craft_fonts::CRAFT_FONTS;
    for f in fonts {
        assert!(!f.bytes.is_empty() && f.licence_text.len() > 100, "{} comes with its licence", f.family);
    }
    // Arabic is drawn (from Noto Sans Arabic) when the build has it; nothing breaks when it hasn't.
    let arabic = ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::proportional(14.0), "مرحبا"));
    assert_eq!(arabic, crate::craft_fonts::has_script("Arab"));
}

/// A remembered window place is used only when it's sensible: a real size, roughly on a screen.
#[test]
fn window_places_open_only_where_they_make_sense() {
    use crate::WindowPlace;
    let p = |x: f32, y: f32, w: f32, h: f32| WindowPlace { x, y, w, h, maximized: false, monitor: None };
    assert!(p(213.0, 157.0, 1011.0, 707.0).usable().is_some());
    assert!(p(-1920.0, 40.0, 900.0, 700.0).usable().is_some(), "a screen to the left");
    assert!(p(100.0, 100.0, 50.0, 40.0).usable().is_none(), "too small to use");
    assert!(p(-32000.0, -32000.0, 900.0, 700.0).usable().is_none(), "Windows' minimized spot");
    assert!(p(f32::NAN, 0.0, 900.0, 700.0).usable().is_none());
    let v: WindowPlace = serde_json::from_value(json!({"x": 1.0, "y": 2.0, "w": 800.0, "h": 600.0})).unwrap();
    assert!(!v.maximized, "saved before maximized was kept");
}

/// On Wayland no window knows where it is (KDE Plasma), and neither its size nor its being
/// maximized was noted, so every start opened a small window. Its size is noted with no place,
/// maximized too (the first thing known of it, or after), and opening again uses both. Under
/// XWayland a window maximized as it opened, which the window manager passed over as it wasn't
/// shown yet, is asked again on its first frame.
#[test]
fn a_window_with_no_known_place_keeps_its_size_and_maximized() {
    use crate::WindowPlace;
    let raw = |info: egui::ViewportInfo, size: egui::Vec2| egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        viewports: std::iter::once((egui::ViewportId::ROOT, info)).collect(),
        ..Default::default()
    };
    // A window of the system's own, as on the desktop (the browser draws them inside the page).
    let system = || {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        ctx
    };
    let noted = |info: egui::ViewportInfo, size: egui::Vec2, place: &mut Option<WindowPlace>| {
        system().run_ui(raw(info, size), |ui| WindowPlace::note(place, ui)).textures_delta.clear();
    };
    // As Wayland says it: no outer or inner rect, only whether it's maximized and its monitor.
    let wayland = |maximized: bool| egui::ViewportInfo {
        maximized: Some(maximized),
        monitor_size: Some(egui::vec2(2560.0, 1440.0)),
        native_pixels_per_point: Some(1.0),
        ..Default::default()
    };
    let mut place = None;
    noted(wayland(false), egui::vec2(1500.0, 900.0), &mut place);
    let p = place.expect("its size noted, with no place known");
    assert_eq!((p.w, p.h, p.maximized), (1500.0, 900.0, false));
    noted(wayland(true), egui::vec2(2560.0, 1400.0), &mut place);
    let p = place.expect("still noted");
    assert!(p.maximized && p.w == 1500.0, "maximized, its own size kept: {p:?}");
    let opened = p.apply(crate::os_window(), 1.0);
    assert_eq!((opened.inner_size, opened.maximized), (Some(egui::vec2(1500.0, 900.0)), Some(true)));
    // Maximized from its very first frame: noted so, with a size to come back to.
    let mut first = None;
    noted(wayland(true), egui::vec2(2560.0, 1400.0), &mut first);
    assert!(first.is_some_and(|p| p.maximized && p.usable().is_some()), "{first:?}");
    // Opened maximized, and not (the window manager passed over it): asked again, once its
    // monitor is known; already maximized, nothing asked.
    for (now, asked) in [(false, true), (true, false)] {
        let ctx = system();
        let mut out = ctx.run_ui(raw(wayland(now), egui::vec2(1500.0, 900.0)), |ui| crate::after_open(ui, Some(p)));
        out.textures_delta.clear();
        let sent = out.viewport_output.values().flat_map(|v| v.commands.clone()).any(|c| matches!(c, egui::ViewportCommand::Maximized(true)));
        assert_eq!(sent, asked, "maximized now: {now}");
    }
    // Drawn inside the browser's page: the page's size isn't the window's, nothing noted.
    let mut inside = None;
    let ctx = egui::Context::default();
    ctx.run_ui(raw(wayland(false), egui::vec2(1500.0, 900.0)), |ui| WindowPlace::note(&mut inside, ui)).textures_delta.clear();
    assert_eq!(inside, None);
}

/// A subject with a NUL in it (a message's `=?utf-8?q?a=00b?=`, or one pasted) titles its window
/// without it: winit's X11 window takes a title as a C string and panicked on one (as WordCraft
/// found). Every title given as the message's window opens, and the main window's.
#[test]
fn a_window_title_never_holds_a_nul() {
    let (mut a, dir) = app("nul-title");
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({ "subject": "a\u{0}b" }));
    // Run as the desktop runs them: its windows of their own as windows, each drawn in a pass of
    // its own within the main window's, as eframe draws them (on this test's thread alone).
    let titles = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let given = |out: &egui::FullOutput, titles: &mut Vec<String>| {
        for v in out.viewport_output.values() {
            titles.extend(v.builder.title.clone());
            titles.extend(v.commands.iter().filter_map(|c| match c {
                egui::ViewportCommand::Title(t) => Some(t.clone()),
                _ => None,
            }));
        }
    };
    let seen = titles.clone();
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        seen.borrow_mut().extend(viewport.builder.title.clone());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut out = ctx.run_ui(
            RawInput {
                viewport_id: viewport.ids.this,
                viewports: std::iter::once((viewport.ids.this, egui::ViewportInfo::default())).collect(),
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                (viewport.viewport_ui_cb)(ui);
            },
        );
        out.textures_delta.clear();
        given(&out, &mut seen.borrow_mut());
    });
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    for _ in 0..3 {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            a.logic(ui.ctx());
            a.ui(ui);
        });
        out.textures_delta.clear();
        given(&out, &mut titles.borrow_mut());
    }
    let titles = titles.borrow();
    assert!(titles.iter().any(|t| t.starts_with("ab")), "the subject titles its window: {titles:?}");
    assert!(titles.iter().all(|t| !t.contains('\0')), "{titles:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A window restored onto a monitor that went away is brought back, centred on the primary one;
/// one on the monitor it was saved on stays put; a maximized one fills whichever monitor it gets.
#[test]
fn a_window_whose_monitor_went_comes_back_on_screen() {
    use crate::WindowPlace;
    let saved = WindowPlace { x: 2100.0, y: 50.0, w: 1200.0, h: 800.0, maximized: false, monitor: Some([1920.0, 1080.0]) };
    let info = |monitor: egui::Vec2| egui::ViewportInfo { monitor_size: Some(monitor), ..Default::default() };
    assert_eq!(saved.rescue(&info(egui::vec2(1600.0, 900.0)), 1.0), Some(egui::pos2(200.0, 50.0)));
    assert_eq!(saved.rescue(&info(egui::vec2(1920.0, 1080.0)), 1.0), None, "the same monitor");
    assert_eq!(saved.rescue(&egui::ViewportInfo::default(), 1.0), None, "not known yet");
    assert_eq!(WindowPlace { maximized: true, ..saved }.rescue(&info(egui::vec2(1600.0, 900.0)), 1.0), None);
    assert_eq!(WindowPlace { monitor: None, ..saved }.rescue(&info(egui::vec2(1600.0, 900.0)), 1.0), None, "saved before monitors were kept");
}

/// A window too big for its screen, frame included, shrinks to fit and is centred; one that fits
/// is left alone; the system's own placement counts its position, a restored one only its size.
#[test]
fn a_window_too_big_for_its_screen_shrinks_to_fit() {
    use crate::WindowPlace;
    let rect = |x: f32, y: f32, w: f32, h: f32| egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
    let info = |outer: egui::Rect, inner: egui::Rect, monitor: egui::Vec2| egui::ViewportInfo {
        outer_rect: Some(outer),
        inner_rect: Some(inner),
        monitor_size: Some(monitor),
        ..Default::default()
    };
    let laptop = egui::vec2(1366.0, 768.0);
    // 1320 x 820 with a 31-point title bar on a 1366 x 768 screen.
    let big = info(rect(26.0, 26.0, 1336.0, 859.0), rect(34.0, 57.0, 1320.0, 820.0), laptop);
    let (pos, size) = WindowPlace::fit(&big, true, 1.0).unwrap();
    assert!(size.x + 16.0 <= laptop.x - 96.0 + 0.5 && size.y + 39.0 <= laptop.y - 96.0 + 0.5, "{size:?}");
    assert!(pos.x >= 0.0 && pos.y >= 0.0);
    // Fits: nothing to do.
    let fits = info(rect(100.0, 100.0, 1016.0, 739.0), rect(108.0, 131.0, 1000.0, 700.0), egui::vec2(1920.0, 1080.0));
    assert_eq!(WindowPlace::fit(&fits, true, 1.0), None);
    // Placed by the system past the screen's edge (not too big): moved; restored there: left.
    let past = info(rect(900.0, 300.0, 1016.0, 600.0), rect(908.0, 331.0, 1000.0, 561.0), egui::vec2(1920.0, 1080.0));
    assert!(WindowPlace::fit(&past, false, 1.0).is_some());
    assert_eq!(WindowPlace::fit(&past, true, 1.0), None);
    // Maximized: fills its monitor already.
    let max = egui::ViewportInfo { maximized: Some(true), ..big };
    assert_eq!(WindowPlace::fit(&max, true, 1.0), None);
}

/// A damaged system font (or a file that isn't a font, or a collection index past its end)
/// panicked in egui's `set_fonts` at start-up before egui 0.37 (GridCraft found); egui now skips
/// such a face. This keeps it so: the window still draws with them installed.
#[test]
fn a_damaged_system_font_doesnt_stop_the_window() {
    let real = crate::craft_fonts::fallbacks().next().map(|f| f.bytes.to_vec());
    let garbage = b"not a font at all, just text".to_vec();
    let truncated = real.as_ref().map(|r| r[..r.len().min(200)].to_vec()).unwrap_or_else(|| b"\x00\x01\x00\x00\x00\x0c".to_vec());
    // Installed as install_fonts_with does, without noting the main font's coverage (which other
    // tests share): first in every family, a collection index past its end among them.
    let mut defs = egui::FontDefinitions::default();
    for (name, bytes, index) in [("garbage", garbage.clone(), 0), ("truncated", truncated, 0), ("past-end", garbage, 3)] {
        let mut data = egui::FontData::from_owned(bytes);
        data.index = index;
        defs.font_data.insert(name.into(), std::sync::Arc::new(data));
        for family in defs.families.values_mut() {
            family.insert(0, name.into());
        }
    }
    let ctx = egui::Context::default();
    ctx.set_fonts(defs);
    let (mut a, dir) = app("bad-fonts");
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+Q is Mark as read (Outlook's): it marked the message read and then closed Quatrelle,
/// egui's own quit shortcut being Ctrl+Q too. Now the window stays (a Mac keeps Cmd+Q to quit).
#[test]
fn ctrl_q_marks_read_and_keeps_the_window() {
    let (mut a, dir) = app("ctrl-q");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let k = a.session.list.iter().find(|m| !m.flags.seen).map(|m| m.key.clone()).unwrap();
    a.run("list.select", json!({"key": k.to_id()}));
    frame(&ctx, &mut a, vec![]);
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
        events: vec![key(Key::Q, Modifiers::COMMAND)],
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let closes = out.viewport_output.values().flat_map(|v| v.commands.iter()).any(|c| matches!(c, egui::ViewportCommand::Close));
    assert!(a.session.summary(&k).is_some_and(|m| m.flags.seen), "marked read");
    if cfg!(target_os = "macos") {
        assert!(closes, "Cmd+Q quits on a Mac");
    } else {
        assert!(!closes, "the window stays");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// An invitation opened in a window of its own has its Accept, Tentative and Decline buttons
/// there too (only the reading pane had them), and answering it there answers that message:
/// the window closes and the invitation leaves the Inbox, as Outlook does.
#[test]
fn an_invitation_in_a_window_can_be_answered_there() {
    use egui::Shape;
    let (mut a, dir) = app("window-invite");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let invitation = a.session.list.iter().find(|m| m.subject == "Sound mix, version 3").map(|m| m.key.clone()).unwrap();
    let other = a.session.list.iter().find(|m| m.key != invitation).map(|m| m.key.clone()).unwrap();
    a.run("message.popOut", json!({"key": invitation.to_id()}));
    a.run("list.open", json!({"key": other.to_id()}));
    let size = egui::vec2(1280.0, 800.0);
    let mut shapes = Vec::new();
    for _ in 0..4 {
        shapes = frame_shapes(&ctx, &mut a, vec![], size);
    }
    let texts: Vec<String> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    for label in ["Accept", "Tentative", "Decline"] {
        assert!(texts.iter().any(|t| t == label), "{label} in the window: {texts:?}");
    }
    // What a click there sends: that window's message first, then the answer.
    a.act(crate::Action::Open(invitation.clone()));
    a.act(crate::Action::Run("invite.respond", json!({"answer": "accepted"})));
    assert!(a.session.windows.is_empty(), "its window closes");
    assert!(!a.session.list.iter().any(|m| m.key == invitation), "and it leaves the Inbox");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the desktop hands over for one file let go over the window.
#[derive(Debug)]
struct LetGo(std::path::PathBuf);

impl egui::DroppedFile for LetGo {
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|why| format!("{}: {why}", self.0.display()))
    }

    fn path(&self) -> &std::path::Path {
        self.0.as_path()
    }
}

/// Files dropped on the main window with nothing being written there start a message with them
/// attached, as Outlook does (from upstream 865a712); while they're held over it, it says so; a
/// folder alone starts none, and a file dropped once the message is there is attached to it.
#[test]
fn files_dropped_on_the_main_window_start_a_message() {
    use std::path::PathBuf;
    let attached = |a: &MailApp| -> Vec<String> { a.session.all_composes().flat_map(|c| c.attachments.iter().map(|x| x.name.clone())).collect() };
    let (mut a, dir) = app("drop-main");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.compose.is_none());
    let file = dir.join("brief.pdf");
    std::fs::write(&file, b"%PDF-1.4").unwrap();
    let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0)));
    let held = RawInput {
        screen_rect: screen,
        hovered_files: vec![egui::HoveredFile { path: Some(file.clone()), mime: String::new() }],
        ..Default::default()
    };
    let mut out = ctx.run_ui(held, |ui| a.ui(ui));
    out.textures_delta.clear();
    assert!(a.session.compose.is_none(), "held over it, nothing yet");
    let drop = |a: &mut MailApp, files: Vec<PathBuf>| {
        let dropped: Vec<egui::DroppedFileHandle> = files.into_iter().map(|f| std::sync::Arc::new(LetGo(f)) as egui::DroppedFileHandle).collect();
        let mut out = ctx.run_ui(RawInput { screen_rect: screen, dropped_files: dropped, ..Default::default() }, |ui| a.ui(ui));
        out.textures_delta.clear();
        frame(&ctx, a, vec![]);
    };
    // A folder alone: nothing to attach, no message.
    drop(&mut a, vec![dir.clone()]);
    assert!(a.session.all_composes().next().is_none(), "a folder starts no message");
    drop(&mut a, vec![file, "relative.txt".into()]);
    assert_eq!(attached(&a), ["brief.pdf"], "the file with no path to read is left");
    // Dropped again while it's being written: attached to it, not another message.
    let again = dir.join("notes.txt");
    std::fs::write(&again, b"n").unwrap();
    drop(&mut a, vec![again]);
    assert_eq!(a.session.all_composes().count(), 1);
    assert_eq!(attached(&a), ["brief.pdf", "notes.txt"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A backend that keeps the jobs it's given.
#[derive(Clone, Default)]
struct Kept(std::sync::Arc<std::sync::Mutex<Vec<quatrelle_engine::model::Job>>>);

impl crate::Backend for Kept {
    fn submit(&mut self, job: quatrelle_engine::model::Job) {
        if let Ok(mut j) = self.0.lock() {
            j.push(job);
        }
    }
    fn poll(&mut self) -> Vec<quatrelle_engine::model::Event> {
        Vec::new()
    }
}

/// Issue #38: Outlook message files and `.eml` files dropped on the main window go into the
/// folder open (it says so while they're held over it); other files dropped with them start a
/// message with them attached. What went in is said once the folder has them.
#[test]
fn message_files_dropped_on_the_window_go_into_the_folder_open() {
    let attached = |a: &MailApp| -> Vec<String> { a.session.all_composes().flat_map(|c| c.attachments.iter().map(|x| x.name.clone())).collect() };
    let (mut a, dir) = app("drop-messages");
    let kept = Kept::default();
    a.backend = Box::new(kept.clone());
    let ctx = egui::Context::default();
    a.session.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    frame(&ctx, &mut a, vec![]);
    let (msg, eml, pdf) = (dir.join("figures.msg"), dir.join("hello.eml"), dir.join("brief.pdf"));
    for (p, b) in [(&msg, &b"\xD0\xCF\x11\xE0"[..]), (&eml, b"Subject: x\r\n\r\ny"), (&pdf, b"%PDF-1.4")] {
        std::fs::write(p, b).unwrap();
    }
    let dropped: Vec<egui::DroppedFileHandle> =
        vec![std::sync::Arc::new(LetGo(msg.clone())), std::sync::Arc::new(LetGo(eml.clone())), std::sync::Arc::new(LetGo(pdf))];
    let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0)));
    let mut out = ctx.run_ui(RawInput { screen_rect: screen, dropped_files: dropped, ..Default::default() }, |ui| a.ui(ui));
    out.textures_delta.clear();
    frame(&ctx, &mut a, vec![]);
    let jobs = kept.0.lock().unwrap().clone();
    let filed: Vec<&Vec<String>> = jobs
        .iter()
        .filter_map(|j| {
            if let quatrelle_engine::model::Job::FileMessages { folder, paths, .. } = j { (folder == "INBOX").then_some(paths) } else { None }
        })
        .collect();
    assert_eq!(filed, [&vec![msg.to_string_lossy().into_owned(), eml.to_string_lossy().into_owned()]], "{jobs:?}");
    assert_eq!(attached(&a), ["brief.pdf"], "the rest attached to a new message");
    a.session.apply(quatrelle_engine::model::Event::MessagesFiled { account: "sample".into(), folder: "INBOX".into(), added: 2, failed: Vec::new() });
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.notices.last().is_some_and(|n| n.text.contains('2') && !n.error), "{:?}", a.session.notices.last());
    let _ = std::fs::remove_dir_all(dir);
}

/// Every window of Quatrelle's own carries its app id, as the main one does: a Wayland dock
/// shows Quatrelle's icon on it and window rules can match it. Each is built from `os_window`,
/// which no window of the UI's own goes around.
#[test]
fn windows_of_their_own_carry_the_app_id() {
    assert_eq!(crate::os_window().app_id.as_deref(), Some(crate::APP_ID));
    fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, found);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("os_windows.rs") && !p.starts_with(dir.join("tests")) {
                let text = std::fs::read_to_string(&p).unwrap();
                for (n, line) in text.lines().enumerate() {
                    if line.contains(concat!("ViewportBuilder::", "default()")) {
                        found.push(format!("{}:{}", p.display(), n + 1));
                    }
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
    assert!(found.is_empty(), "windows built without Quatrelle's app id: {found:?}");
}
