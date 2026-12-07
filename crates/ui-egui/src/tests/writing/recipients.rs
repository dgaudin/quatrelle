// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A dialog's OK that its command refuses.

use super::*;

/// A dialog's OK refused by the command is said, even by a dialog with no error line of its
/// own (Select Names, Ctrl+Enter's question), and with no dialog open at all.
#[test]
fn a_refused_dialog_submit_is_said() {
    let (mut a, dir) = app("names-refused");
    let ctx = egui::Context::default();
    a.session.prefs.new_mail_window = false;
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    frame(&ctx, &mut a, vec![]);
    let c = a.session.compose.clone().unwrap();
    a.ui.dialog = Some(Dialog::select_names(&c, "to"));
    frame(&ctx, &mut a, vec![]);
    // The message went to be sent while the names were being picked: OK can't change it.
    if let Some(c) = a.session.compose.as_mut() {
        c.sending = true;
    }
    let before = a.session.notices.len();
    a.act(crate::Action::Submit("compose.update", json!({"to": "zoe@studio.example", "cc": "", "bcc": ""})));
    assert!(matches!(a.ui.dialog, Some(Dialog::SelectNames(_))), "the dialog stays, to be put right or cancelled");
    let said = a.session.notices.get(before).unwrap_or_else(|| panic!("nothing said: {:?}", a.session.notices));
    assert!(said.error && said.text.contains("being sent"), "{said:?}");
    // A question with no error line says it the same way.
    a.ui.dialog = Some(Dialog::CtrlEnter { remember: false });
    a.act(crate::Action::Submit("compose.update", json!({"to": "zoe@studio.example", "cc": "", "bcc": ""})));
    assert_eq!(a.session.notices.len(), before + 2, "{:?}", a.session.notices);
    assert!(a.session.notices.last().is_some_and(|n| n.error && n.text.contains("being sent")));
    // No dialog open: said all the same.
    a.ui.dialog = None;
    a.act(crate::Action::Submit("rules.set", json!({"rules": "not a list"})));
    assert_eq!(a.session.notices.len(), before + 3, "{:?}", a.session.notices);
    assert!(a.session.notices.last().is_some_and(|n| n.error));
    // A dialog with its own error line keeps showing it there, and only there.
    a.ui.dialog = Some(Dialog::rule_from("zoe@studio.example", None, false, None));
    a.act(crate::Action::Submit("rules.set", json!({"rules": "not a list"})));
    assert_eq!(a.session.notices.len(), before + 3, "{:?}", a.session.notices);
    let Some(Dialog::EditRule(f)) = &a.ui.dialog else { panic!("no dialog") };
    assert!(f.error.as_ref().is_some_and(|e| !e.starts_with("bad parameters")), "{:?}", f.error);
    let _ = std::fs::remove_dir_all(dir);
}

/// The texts a frame drew, with where.
fn drawn_texts(shapes: &[egui::Shape]) -> Vec<(String, egui::Rect)> {
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
            _ => None,
        })
        .collect()
}

/// Upstream #379: the line under To runs under its whole field, chips and all, from after its
/// label to where Subject's line ends. The fork's people field draws its line across the whole
/// body (look/people_field/chips.rs), proven here.
#[test]
fn the_line_under_to_runs_under_its_chips() {
    let (mut a, dir) = app("to-underline");
    let ctx = egui::Context::default();
    a.session.prefs.new_mail_window = false;
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "Zoe Park <zoe@studio.example>"}));
    let size = egui::vec2(1280.0, 800.0);
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let texts = drawn_texts(&shapes);
    // The chip right of To's label (the suggestion list may hold a Zoe Park of its own).
    let label = texts.iter().find(|(t, _)| t == "To").map(|(_, r)| *r).expect("To's label");
    let chip = texts.iter().find(|(t, r)| t == "Zoe Park" && r.left() > label.right()).map(|(_, r)| *r).expect("the chip");
    let subject = texts.iter().find(|(t, _)| t == "Add a subject").map(|(_, r)| *r).expect("Subject's box");
    let lines: Vec<(f32, f32, f32)> = shapes
        .iter()
        .filter_map(|s| match &s {
            egui::Shape::LineSegment { points: [p, q], .. } if (p.y - q.y).abs() < 0.5 => Some((p.y, p.x.min(q.x), p.x.max(q.x))),
            _ => None,
        })
        .collect();
    let under = |r: egui::Rect| {
        lines.iter().copied().filter(|(y, ..)| *y > r.bottom() && *y < r.bottom() + 12.0).max_by(|a, b| (a.2 - a.1).total_cmp(&(b.2 - b.1)))
    };
    let to_line = under(chip).expect("a line under the To row");
    let subject_line = under(subject).expect("a line under Subject");
    assert!(to_line.1 <= chip.left() && to_line.2 >= chip.right(), "under the chip {chip:?}: {to_line:?}");
    assert!((to_line.2 - subject_line.2).abs() <= 1.0, "ends where Subject's does: {to_line:?} {subject_line:?}");
    let _ = std::fs::remove_dir_all(dir);
}
