// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what File › Options sets for writing, the calendar and quitting, drawn in light and
//! dark, in a right-to-left language and in a narrow window, with nothing that panics. With
//! `QUATRELLE_FRAME_PNG` set to a folder, each is painted there.

use super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::Action;

struct Painter {
    ctx: egui::Context,
    tex: Textures,
    folder: Option<std::path::PathBuf>,
}

impl Painter {
    fn paint(&mut self, a: &mut MailApp, name: &str, size: (usize, usize)) {
        for _ in 0..5 {
            frame_with_size(&self.ctx, a, &mut self.tex, vec![], None, size);
        }
        let png = self.folder.as_ref().map(|d| d.join(format!("defaults-{name}.png")));
        let (_, shapes) = frame_with_size(&self.ctx, a, &mut self.tex, vec![], png, size);
        assert!(shapes.len() > 20, "{name} is drawn");
    }
}

#[test]
fn the_defaults_draw_in_every_look() {
    let (mut a, dir) = app("defaults-looks");
    let mut p = Painter {
        ctx: egui::Context::default(),
        tex: Textures::default(),
        folder: std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from),
    };
    a.session.prefs.reply_window = false;
    a.session.clock.zone = quatrelle_engine::model::zone::Zone::named("Europe/Paris");
    a.run("options.writingLook", json!({"font": "Georgia", "color": "#002060"}));
    a.run("options.writingLook", json!({"for": "reply", "color": "#0070c0"}));
    a.run("options.original", json!({"reply": "prefix", "forward": "attach"}));
    a.run("options.emptyDeletedOnQuit", json!({"on": true}));
    a.run("options.startFolder", json!({"at": "folder", "account": "sample", "folder": "Sent"}));
    a.run("calendar.secondZone", json!({"zone": "America/New_York"}));
    let looks = [("fr", false, 1180), ("fr", true, 1180), ("he", false, 1180), ("de", true, 760)];
    for (lang, dark, wide) in looks {
        a.ui.language = lang.into();
        a.ui.dark = Some(dark);
        let name = |what: &str| format!("{what}-{lang}-{}", if dark { "dark" } else { "light" });
        for section in ["general", "mail", "calendar"] {
            crate::tests::tour::open_at(&mut a, crate::backstage::Page::Options, section);
            p.paint(&mut a, &name(section), (wide, if section == "mail" { 2600 } else { 1500 }));
        }
        a.ui.backstage = None;
        // The week the two zones aren't as far apart, and the day New York goes back.
        a.run("view.module", json!({"name": "calendar"}));
        a.run("calendar.goto", json!({"date": "2026-10-28"}));
        for mode in ["week", "day"] {
            a.run("calendar.view", json!({"mode": mode}));
            p.paint(&mut a, &name(mode), (wide, 1000));
        }
        a.run("view.module", json!({"name": "mail"}));
        for how in ["prefix", "indent"] {
            a.run("options.original", json!({"reply": how}));
            let open = a.session.list.iter().find(|m| m.subject == "Open call: winter group show").map(|m| m.key.to_id()).unwrap();
            a.run("list.open", json!({"key": open}));
            a.run("mail.reply", json!({}));
            a.run("compose.replaceText", json!({"from": 0, "to": 0, "text": "Merci, c'est noté."}));
            p.paint(&mut a, &name(&format!("reply-{how}")), (wide, 1100));
            a.run("compose.discard", json!({}));
        }
        a.act(Action::Quit);
        a.ui.close_now = false;
        let key = a.session.list.first().map(|m| m.key.to_id()).unwrap();
        a.run("mail.delete", json!({"keys": [key]}));
        let mut what = a.session.deleted_items();
        what.push(quatrelle_engine::DeletedItems { account: "x".into(), name: "zoe@example.org".into(), more: 12, later: true, ..what[0].clone() });
        a.ui.dialog = Some(Dialog::EmptyOnClose(what));
        p.paint(&mut a, &name("quit"), (wide, 700));
        a.ui.dialog = None;
    }
    let _ = std::fs::remove_dir_all(dir);
}
