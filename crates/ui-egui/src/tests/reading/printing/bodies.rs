// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message printed as it reads: its pictures drawn, trapped ones left out, its text alone when
//! that's chosen, and everything made off the window's thread.

use super::*;

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A message in HTML whose own pictures are `pictures`, under `cid:p0`, `cid:p1`…
fn open_html(a: &mut MailApp, uid: u32, html: &str, pictures: &[Vec<u8>]) {
    let mut raw = format!(
        "From: Ann <ann@news.example>\r\nSubject: Paper\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=b\r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n"
    )
    .into_bytes();
    for (i, p) in pictures.iter().enumerate() {
        raw.extend(format!("--b\r\nContent-Type: image/png; name=p{i}.png\r\nContent-ID: <p{i}>\r\nContent-Disposition: inline\r\nContent-Transfer-Encoding: binary\r\n\r\n").bytes());
        raw.extend(p);
        raw.extend(b"\r\n");
    }
    raw.extend(b"--b--\r\n");
    open_raw(a, uid, &raw);
}

fn pictures_in(pdf: &[u8]) -> usize {
    String::from_utf8_lossy(pdf).matches("/Subtype /Image").count()
}

/// Its own pictures are drawn, a transparent one on white; one that says it's enormous, one cut
/// short and one that's no picture are left out, and the rest prints.
#[test]
fn pictures_are_drawn_and_trapped_ones_left_out() {
    let (mut a, dir, _) = reading("print-body-pictures");
    let good = png(40, 20);
    // Its header says 60,000 by 60,000 dots.
    let mut huge = good.clone();
    huge[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    let cut = good[..good.len() / 2].to_vec();
    let html = "<p>before</p><p><img src='cid:p0' alt='good'></p><p><img src='cid:p1' alt='too large'></p><p><img src='cid:p2' alt='cut'></p><p><img src='cid:p3' alt='no picture'></p><p>after</p>";
    open_html(&mut a, 9_101, html, &[good, huge, cut, b"<svg onload=x>".to_vec()]);
    let pdf = a.session.message_pdf().unwrap();
    let text = quatrelle_engine::print::text_of(&pdf);
    assert_eq!(pictures_in(&pdf), 1, "{text}");
    for words in ["before", "after", "[too", "[no"] {
        assert!(text.contains(words), "{words}: {text}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The print page's two choices for mail: its text alone, the addresses of its links. Each lays the
/// pages out again and is kept with the page setup; the list has neither.
#[test]
fn the_page_offers_the_text_alone_and_the_links() {
    let (mut a, dir, _) = reading("print-body-choices");
    open_html(&mut a, 9_102, "<h1>Heading</h1><p>See <a href='https://example.com/plan'>the plan</a> <img src='cid:p0'></p>", &[png(4, 4)]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    let pdf = |a: &mut MailApp| shown(a).preview.shown.clone().expect("the document made").pdf.to_vec();
    assert_eq!(pictures_in(&pdf(&mut a)), 1);
    let at = |a: &mut MailApp, name: &str| nodes(&ctx, a).into_iter().find(|(l, _)| l == name).map(|(_, r)| r.left_center() + egui::vec2(8.0, 0.0));
    let links = at(&mut a, "The addresses of links, beside them").expect("offered");
    press(&ctx, &mut a, links);
    settle(&ctx, &mut a);
    let text = printed_text(&mut a).0;
    assert!(a.session.prefs.print_setups.of("memo").links && text.contains("example.com/plan"), "{text}");
    let only = at(&mut a, "Text only").expect("offered");
    press(&ctx, &mut a, only);
    settle(&ctx, &mut a);
    assert!(a.session.prefs.print_setups.of("memo").text);
    assert_eq!(pictures_in(&pdf(&mut a)), 0);
    assert!(printed_text(&mut a).0.contains("Heading"));
    // The reading pane gone on: the message asked for still changes with its setup.
    let other = a.session.list[1].key.clone();
    a.run("list.open", json!({"key": other.to_id()}));
    a.run("print.pageSetup", json!({"style": "memo", "text": false}));
    settle(&ctx, &mut a);
    assert_eq!(pictures_in(&pdf(&mut a)), 1);
    if let What::Mail { table, .. } = &mut shown(&mut a).what {
        *table = true;
    }
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    assert!(at(&mut a, "Text only").is_none(), "a list has no body");
    let _ = std::fs::remove_dir_all(dir);
}

/// Save as PDF asks where, then makes the pages off the window's thread: nothing is written until
/// they're made, and closing meanwhile waits for them.
#[test]
fn save_as_pdf_is_made_off_the_windows_thread() {
    let (mut a, dir, desk) = reading("print-body-save");
    open_html(&mut a, 9_103, "<p>Words to keep</p>", &[]);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    desk.borrow_mut().held = Some(Vec::new());
    a.act(crate::Action::ExportPdf);
    settle(&ctx, &mut a);
    let name = desk.borrow().saves.last().cloned().expect("asked where");
    let path = dir.join("saved").join(name);
    assert!(!path.exists() && a.printing_closing(), "still being made");
    let held = desk.borrow_mut().held.as_mut().map(std::mem::take).unwrap();
    assert!(!held.is_empty());
    held.into_iter().for_each(|w| (w.run)());
    settle(&ctx, &mut a);
    let text = quatrelle_engine::print::text_of(&std::fs::read(&path).unwrap());
    assert!(text.contains("Words"), "{text}");
    assert!(last_notice(&a).is_some_and(|(said, error)| said.starts_with("Saved") && !error));
    let _ = std::fs::remove_dir_all(dir);
}
