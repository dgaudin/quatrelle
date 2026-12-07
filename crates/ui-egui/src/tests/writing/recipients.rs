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

/// Upstream #376: in every language, Send holds its word inside its button, and each label (To,
/// Cc, Bcc, Subject) ends before its field's line starts. In Russian "Отправить" ran past Send's
/// edge and "Скрытая копия" ran into its field.
#[test]
fn send_and_the_labels_fit_their_words_in_every_language() {
    use crate::i18n::Lang;
    let (mut a, dir) = app("form-languages");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    frame_sized(&ctx, &mut a, vec![], size);
    a.run("mail.new", json!({}));
    if let Some(c) = a.session.compose.as_mut() {
        c.show_cc = true;
    }
    let lines_of = |shapes: &[egui::Shape]| -> Vec<(f32, f32, f32)> {
        shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::LineSegment { points: [p, q], .. } if (p.y - q.y).abs() < 0.5 => Some((p.y, p.x.min(q.x), p.x.max(q.x))),
                _ => None,
            })
            .collect()
    };
    for lang in Lang::all() {
        let code = lang.code();
        a.ui.language = code.into();
        for _ in 0..3 {
            frame_sized(&ctx, &mut a, vec![], size);
        }
        let shapes = frame_shapes(&ctx, &mut a, vec![], size);
        let texts = drawn_texts(&shapes);
        let lines = lines_of(&shapes);
        // Send: its word inside its button (the filled rect around the word), with room to spare.
        let send_word =
            texts.iter().find(|(t, _)| t.as_str() == crate::i18n::tr(lang, "Send")).map(|(_, r)| *r).unwrap_or_else(|| panic!("{code}: Send's word"));
        let send_rect = shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Rect(r) if r.fill.a() > 0 && r.rect.contains(send_word.center()) => Some(r.rect),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{code}: Send's button"));
        assert!(
            send_word.left() >= send_rect.left() + 4.0 && send_word.right() <= send_rect.right() - 4.0,
            "{code}: {send_word:?} inside {send_rect:?}"
        );
        // Each label clear of its field: the line under its row starts after the label; and every
        // field starts at the same column (the widest label's, not "Cc"'s alone).
        let mut field_starts = Vec::new();
        for key in ["To", "Cc", "Bcc", "Subject"] {
            let name = crate::i18n::tr(lang, key);
            let label = texts
                .iter()
                .filter(|(t, _)| t.as_str() == name)
                .map(|(_, r)| *r)
                .min_by(|a, b| a.left().total_cmp(&b.left()))
                .unwrap_or_else(|| panic!("{code}: {name}"));
            let line = lines
                .iter()
                .copied()
                .filter(|(y, ..)| *y > label.bottom() && *y < label.bottom() + 14.0)
                .max_by(|x, y| (x.2 - x.1).total_cmp(&(y.2 - y.1)))
                .unwrap_or_else(|| panic!("{code}: a line under {name}"));
            assert!(line.1 >= label.right() - 1.0, "{code}: {name} {label:?} clear of its field's line {line:?}");
            field_starts.push(line.1);
        }
        // (The Subject row's line starts 8 points left of the people fields': its label is a
        // plain one, the fields' a button with its gap — as it always was.)
        assert!(
            field_starts.iter().max_by(|a, b| a.total_cmp(b)).unwrap() - field_starts.iter().min_by(|a, b| a.total_cmp(b)).unwrap() <= 9.0,
            "{code}: the fields don't start at one column: {field_starts:?}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}
