// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The folder pane: a collapsed folder opens when mail or a folder dragged there is held over
//! it for a second, to drop into a folder inside it, as in Outlook (upstream #437).

use super::*;

/// A frame at `time` (the drag's hold is counted on it), and what it drew, flattened.
pub(super) fn frame_at(ctx: &egui::Context, a: &mut MailApp, time: f64, events: Vec<Event>, size: egui::Vec2) -> Vec<egui::Shape> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), time: Some(time), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let mut shapes = Vec::new();
    fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
        match s {
            egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
            s => out.push(s),
        }
    }
    for s in out.shapes {
        flat(s.shape, &mut shapes);
    }
    shapes
}

/// Mail held over a collapsed folder opens it after a second, so it can be dropped into a
/// folder inside (upstream #437, as Outlook does): the folder had to be opened before the
/// drag. Passing over it doesn't, and one already open stays as it is.
#[test]
fn a_collapsed_folder_opens_when_mail_is_held_over_it() {
    use quatrelle_engine::model::Folder;
    let (mut a, _) = app("folder-opens-held");
    let folder = |path: &str| Folder { account: "sample".into(), path: path.into(), delimiter: Some('/'), selectable: true, ..Default::default() };
    a.session.apply(MailEvent::Folders {
        account: "sample".into(),
        folders: vec![
            folder("Inbox"),
            folder("Projects"),
            folder("Projects/p0"),
            folder("Projects/p0/x"),
            folder("Projects/p1"),
            folder("Projects/p1/y"),
        ],
    });
    a.run("view.collapse", json!({"key": "folder:sample/Projects/p0"}));
    a.run("view.collapse", json!({"key": "folder:sample/Projects/p1"}));
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    let at_time = |a: &mut MailApp, time: f64, events: Vec<Event>| frame_at(&ctx, a, time, events, size);
    let row = |shapes: &[egui::Shape], name: &str| {
        text_at(shapes, name).unwrap_or_else(|| {
            let all: Vec<String> = shapes
                .iter()
                .filter_map(|s| match s {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            panic!("{name}: no such row; texts: {all:?}")
        })
    };
    let collapsed = |a: &MailApp, path: &str| a.session.prefs.collapsed.contains(&format!("folder:sample/{path}"));
    egui::DragAndDrop::set_payload(&ctx, crate::list::DragKeys(Vec::new()));
    // Over p0 for half a second, then over p1 for a second and more. The first frames settle the
    // window; the rows are read once they stay put.
    let mut shapes = at_time(&mut a, 0.0, vec![]);
    let mut last = None;
    for _ in 0..40 {
        let now = text_at(&shapes, "p0");
        if now.is_some() && now == last {
            break;
        }
        last = now;
        shapes = at_time(&mut a, 0.0, vec![]);
    }
    let (p0, p1) = (row(&shapes, "p0"), row(&shapes, "p1"));
    at_time(&mut a, 0.1, vec![Event::PointerMoved(p0)]);
    at_time(&mut a, 0.6, vec![]);
    at_time(&mut a, 0.7, vec![Event::PointerMoved(p1)]);
    at_time(&mut a, 1.2, vec![]);
    assert!(collapsed(&a, "Projects/p1"), "not yet");
    at_time(&mut a, 1.8, vec![]);
    assert!(!collapsed(&a, "Projects/p1"), "held a second: open");
    assert!(collapsed(&a, "Projects/p0"), "passed over: as it was");
    // Open now: held over it longer, it stays open.
    at_time(&mut a, 3.0, vec![]);
    assert!(!collapsed(&a, "Projects/p1"));
    egui::DragAndDrop::clear_payload(&ctx);
    // With nothing dragged, the pointer resting on a folder opens nothing.
    at_time(&mut a, 3.1, vec![Event::PointerMoved(p0)]);
    at_time(&mut a, 5.0, vec![]);
    assert!(collapsed(&a, "Projects/p0"));
}
