// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The text's own groups in the message window's ribbon: typeface, size, bold and the rest, colours,
//! lists, indents and alignment.

use super::*;

/// What the text's group takes on three rows, until it has been drawn so: the first one's boxes
/// and buttons.
pub(super) const ON_THREE_ROWS: f32 = 246.0;

/// Font, on two rows: typeface, size, bigger, smaller, clear; bold, italic, underline,
/// strikethrough, highlight, colour, and (`with_paragraph`, the Message tab) lists, indents
/// and alignment after them, on a row of their own when the ribbon is `narrow`.
#[allow(clippy::too_many_arguments)]
pub(super) fn font(ui: &mut Ui, t: Tokens, ed: &Editor, c: &Compose, sel: &Range<usize>, ops: &mut Vec<Op>, with_paragraph: bool, narrow: bool) {
    let narrow = narrow && with_paragraph;
    let h = if narrow { FMT_SMALL_H } else { FMT_H };
    let cur =
        ed.typing.clone().unwrap_or_else(|| if sel.is_empty() { typing_style(&c.body, &c.styles, sel.start) } else { c.styles.style(sel.start) });
    let letter = |bold: bool, italic: bool, under: bool, strike: bool| {
        let line = Stroke::new(1.2, t.text);
        TextFormat {
            font_id: if bold { theme::bold(15.0) } else { theme::regular(15.0) },
            color: t.text,
            italics: italic,
            underline: if under { line } else { Stroke::NONE },
            strikethrough: if strike { line } else { Stroke::NONE },
            ..Default::default()
        }
    };
    ui.add_enabled_ui(!c.plain && !c.sending, |ui| {
        ui.allocate_ui_with_layout(vec2(0.0, widgets::RIBBON_BUTTON_H), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, if narrow { 2.0 } else { 4.0 });
            if narrow {
                ui.spacing_mut().interact_size.y = h;
                ui.spacing_mut().button_padding.y = 0.0;
            }
            ui.horizontal(|ui| {
                let shown = cur.font.clone().unwrap_or_else(|| FONTS[0].to_string());
                let r = egui::ComboBox::from_id_salt(("font-name", c.id))
                    .width(if narrow { 100.0 } else { 118.0 })
                    .selected_text(shown.as_str())
                    .show_ui(ui, |ui| {
                        for (i, f) in FONTS.iter().enumerate() {
                            if ui.selectable_label(shown == *f, *f).clicked() {
                                ops.push(Op::Font((i > 0).then(|| f.to_string())));
                            }
                        }
                    });
                key_tips::name(ui, &r.response, tl!("Font"));
                // Text with no size of its own is in the message's (issue #267).
                let shown = cur.size.unwrap_or(c.base_size());
                let r = egui::ComboBox::from_id_salt(("font-size", c.id)).width(48.0).selected_text(shown.to_string()).show_ui(ui, |ui| {
                    for z in rich::SIZES {
                        if ui.selectable_label(shown == z, z.to_string()).clicked() {
                            ops.push(Op::Size(z));
                        }
                    }
                });
                key_tips::name(ui, &r.response, tl!("Size"));
                for (ic, tip, op) in [
                    (Icon::FontGrow, "Increase font size (Ctrl+])", Op::Grow),
                    (Icon::FontShrink, "Decrease font size (Ctrl+[)", Op::Shrink),
                    (Icon::ClearFormat, "Clear all formatting (Ctrl+Space)", Op::Clear),
                ] {
                    if fmt_button(ui, &t, h, Face::Icon(ic), false, tip).clicked() {
                        ops.push(op);
                    }
                }
            });
            ui.horizontal(|ui| {
                for (s, face, on, tip, op) in [
                    ("B", letter(true, false, false, false), cur.bold, "Bold (Ctrl+B)", Op::Bold),
                    ("I", letter(false, true, false, false), cur.italic, "Italic (Ctrl+I)", Op::Italic),
                    ("U", letter(false, false, true, false), cur.underline, "Underline (Ctrl+U)", Op::Underline),
                    ("ab", letter(false, false, false, true), cur.strike, "Strikethrough", Op::Strike),
                ] {
                    if fmt_button(ui, &t, h, Face::Letter(s, face), on, tip).clicked() {
                        ops.push(op);
                    }
                }
                if let Some(h) = color_button(ui, &t, h, "ab", cur.highlight, &HIGHLIGHTS, "No color", "Text highlight color") {
                    ops.push(Op::Highlight(h));
                }
                if let Some(col) = color_button(ui, &t, h, "A", cur.color, &COLORS, "Automatic", "Font color") {
                    ops.push(Op::Color(col));
                }
                if with_paragraph && !narrow {
                    ui.add_space(4.0);
                    paragraph(ui, t, c, sel, ops, h);
                }
            });
            if narrow {
                ui.horizontal(|ui| paragraph(ui, t, c, sel, ops, h));
            }
        });
    });
}

/// Lists, indents and alignment, in buttons `h` tall.
pub(super) fn paragraph(ui: &mut Ui, t: Tokens, c: &Compose, sel: &Range<usize>, ops: &mut Vec<Op>, h: f32) {
    let para = c.styles.para(rich::lines_of(&c.body, sel.start..sel.start).0);
    for (ic, on, tip, op) in [
        (Icon::ListBullet, para.list == List::Bullet, "Bullets (Ctrl+Shift+L)", Op::Bullets),
        (Icon::ListNumber, para.list == List::Number, "Numbering", Op::Numbers),
        (Icon::IndentLess, false, "Decrease indent (Ctrl+Shift+T)", Op::Outdent),
        (Icon::IndentMore, false, "Increase indent (Ctrl+T)", Op::Indent),
        (Icon::AlignLeft, para.align == Align::Left, "Align left (Ctrl+L)", Op::Align(Align::Left)),
        (Icon::AlignCenter, para.align == Align::Center, "Center (Ctrl+E)", Op::Align(Align::Center)),
        (Icon::AlignRight, para.align == Align::Right, "Align right (Ctrl+R)", Op::Align(Align::Right)),
    ] {
        if fmt_button(ui, &t, h, Face::Icon(ic), on, tip).clicked() {
            ops.push(op);
        }
    }
}
