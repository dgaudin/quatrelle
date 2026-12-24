// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: tables pasted into a message (issue #268) — cells copied in Excel pasted are a
//! table in the message, drawn as it will be sent where its text stands; Backspace after it
//! takes it out whole. In the signature editor a table pasted is its text, as before: only a
//! message's own text keeps tables.

use super::markdown::{CLIPBOARD_HTML, clipboard_html, compose, writing};
use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// Cells copied in Excel, as its clipboard HTML has them (lines and alignment in a `<style>`).
const EXCEL: &str = "<html><head><style>.xl65 {border:.5pt solid windowtext; text-align:right}</style></head><body><table>\
    <tr><td class=xl65 style='text-align:left'>Paper</td><td class=xl65>12.50</td></tr>\
    <tr><td class=xl65 style='text-align:left'>Ink</td><td class=xl65>8.00</td></tr></table></body></html>";

/// Every text drawn this frame.
fn drawn_texts(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<String> {
    frame_shapes(ctx, a, vec![], size)
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

#[test]
fn cells_pasted_from_excel_are_a_table_in_the_message() {
    let (mut a, dir, ctx) = writing("paste-table");
    crate::set_clipboard_html(clipboard_html);
    CLIPBOARD_HTML.with(|c| *c.borrow_mut() = Some(EXCEL.into()));
    frame(&ctx, &mut a, vec![Event::Paste("Paper\t12.50\nInk\t8.00".into())]);
    CLIPBOARD_HTML.with(|c| *c.borrow_mut() = None);
    let c = compose(&a);
    assert_eq!(c.body, "Paper\t12.50\nInk\t8.00");
    assert_eq!(c.table_places().len(), 1, "kept as a table");
    assert!(c.bodies().1.is_some_and(|h| h.contains("<table") && h.contains("border-top:1px solid #000000")));

    // Drawn as a table: each cell's text on its own (its text in the message unseen under it).
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let drawn = drawn_texts(&ctx, &mut a, SIZE);
    for cell in ["Paper", "12.50", "Ink", "8.00"] {
        assert!(drawn.iter().any(|d| d.trim() == cell), "{cell} drawn in its cell: {drawn:?}");
    }

    // Backspace right after it takes it out whole.
    frame(&ctx, &mut a, vec![key(Key::Backspace, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    let c = compose(&a);
    assert_eq!(c.body, "");
    assert!(c.table_places().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// In the signature editor (a signature keeps its text, or code of its own) a table pasted is its
/// text, as before: only a message's own text keeps tables.
#[test]
fn a_table_pasted_into_a_signature_is_its_text() {
    let (mut a, dir, ctx) = writing("paste-table-signature");
    crate::set_clipboard_html(clipboard_html);
    a.act(crate::Action::Dialog(crate::Dialog::Signature(Box::new(crate::dialogs::SignatureForm::new(&a.session, "sample", false)))));
    frame(&ctx, &mut a, vec![]);
    let form = |a: &MailApp| match &a.ui.dialog {
        Some(crate::Dialog::Signature(f)) => f.entry().map(|e| e.compose.clone()),
        _ => None,
    };
    let id = crate::rich_edit::body_id(&form(&a).expect("the signature editor"));
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut a, vec![]);
    CLIPBOARD_HTML.with(|c| *c.borrow_mut() = Some(EXCEL.into()));
    frame(&ctx, &mut a, vec![Event::Paste("Paper\t12.50\nInk\t8.00".into())]);
    CLIPBOARD_HTML.with(|c| *c.borrow_mut() = None);
    let c = form(&a).expect("the signature editor");
    assert!(c.body.contains("Paper") && c.body.contains("8.00"), "{:?}", c.body);
    assert!(c.tables.is_empty(), "no table kept");
    let _ = std::fs::remove_dir_all(dir);
}

/// Cancel in the signature editor leaves the account's signature as it was when it opened:
/// the editor keeps its changes in the form until Save, so nothing is written on Cancel.
#[test]
fn cancel_in_the_signature_editor_leaves_the_signature_as_it_was() {
    let (mut a, dir, ctx) = writing("signature-cancel");
    a.run("account.setSignature", json!({"account": "sample", "signature": "R.", "newMessages": true, "replies": true}));
    let before = a.session.account("sample").unwrap().config.clone();
    a.act(crate::Action::Dialog(crate::Dialog::Signature(Box::new(crate::dialogs::SignatureForm::new(&a.session, "sample", false)))));
    frame(&ctx, &mut a, vec![]);
    // The text edited in the form, and none chosen for new messages.
    if let Some(crate::Dialog::Signature(f)) = a.ui.dialog.as_mut() {
        f.entry_mut().unwrap().compose.set_text("Riley, quickly".into());
        f.uses[0].choice.new = None;
    }
    let cancel = settled_text_at(&ctx, &mut a, "Cancel", SIZE).expect("the Cancel button");
    click_at(&ctx, &mut a, cancel, 1, SIZE);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "closed");
    let after = a.session.account("sample").unwrap().config.clone();
    assert_eq!(after.signature, before.signature, "the signature is as it was");
    assert_eq!(after.signature_not_new, before.signature_not_new, "so is its use for new messages");
    assert_eq!(after.signature_not_replies, before.signature_not_replies, "and for replies");
    let _ = std::fs::remove_dir_all(dir);
}

/// Probe (paste from Calc): text after a table pasted above it is drawn below the table, never
/// under it (the signature vanished under a pasted table).
#[test]
fn text_after_a_pasted_table_is_drawn_below_it() {
    let (mut a, dir, ctx) = writing("paste-table-above");
    crate::set_clipboard_html(clipboard_html);
    frame(&ctx, &mut a, vec![Event::Text("Kind regards".into())]);
    frame(&ctx, &mut a, vec![key(Key::Home, Modifiers::COMMAND)]);
    CLIPBOARD_HTML.with(|c| *c.borrow_mut() = Some(EXCEL.into()));
    frame(&ctx, &mut a, vec![Event::Paste("Paper\t12.50\nInk\t8.00".into())]);
    CLIPBOARD_HTML.with(|c| *c.borrow_mut() = None);
    let c = compose(&a);
    assert_eq!(c.body, "Paper\t12.50\nInk\t8.00\nKind regards");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let mut table_bottom = f32::MIN;
    let mut regards_top = None;
    for s in &shapes {
        if let egui::Shape::Text(t) = s {
            let text = t.galley.text();
            if text.trim() == "8.00" || text.trim() == "Ink" {
                table_bottom = table_bottom.max(t.pos.y + t.galley.rect.max.y);
            }
            if let Some(at) = text.find("Kind regards") {
                let idx = text[..at].chars().count();
                regards_top = Some(t.pos.y + t.galley.pos_from_cursor(egui::text::CCursor::new(idx)).min.y);
            }
        }
    }
    let regards_top = regards_top.expect("the text after the table drawn");
    assert!(regards_top >= table_bottom, "the text after the table is below it: table bottom {table_bottom}, text at {regards_top}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Cells copied in LibreOffice Calc: its columns' widths in `<colgroup>`s, none for the table.
const CALC: &str = r##"<html><head><style type="text/css">td { font-size:x-small }</style></head><body>
<table cellspacing="0" border="0"><colgroup width="106"></colgroup><colgroup width="58"></colgroup>
<tr><td height="17" align="left" bgcolor="#B2B2B2">north-link</td><td align="right" bgcolor="#B2B2B2">12</td></tr>
<tr><td height="17" align="left" bgcolor="#E8F2A1">south-link</td><td align="right" bgcolor="#E8F2A1">40</td></tr>
</table></body></html>"##;

/// Probe (paste from Calc): its table is as wide as its columns in the message, not the whole
/// width with its last column against the right edge.
#[test]
fn cells_pasted_from_calc_are_as_wide_as_their_columns() {
    let (mut a, dir, ctx) = writing("paste-calc");
    crate::set_clipboard_html(clipboard_html);
    CLIPBOARD_HTML.with(|c| *c.borrow_mut() = Some(CALC.into()));
    frame(&ctx, &mut a, vec![Event::Paste("north-link\t12\nsouth-link\t40".into())]);
    CLIPBOARD_HTML.with(|c| *c.borrow_mut() = None);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let right_of = |cell: &str| {
        shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().trim() == cell => Some(t.pos.x + t.galley.rect.max.x),
            _ => None,
        })
    };
    let (label, figure) = (right_of("north-link").expect("its label drawn"), right_of("12").expect("its figure drawn"));
    assert!(figure - label < 200.0, "the figure beside its label, not against the right edge: {label} then {figure}");
    let _ = std::fs::remove_dir_all(dir);
}
