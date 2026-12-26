// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message as one of the table's rows: its cells in the columns.

use super::*;

/// A message as a table row: its cells in the columns, as the rules and Quatrelle's own
/// looks have it (bold while unread).
#[allow(clippy::too_many_arguments)]
pub(crate) fn table_row(
    s: &Session,
    t: &theme::Tokens,
    ui: &mut Ui,
    r: Rect,
    cols: &[(Col, f32, f32)],
    m: &Summary,
    (count, unread_in_thread): (usize, usize),
    sent_view: bool,
    ground: Color32,
    style: &quatrelle_engine::RowStyle,
    acts: &mut Vec<Action>,
) {
    let id = ui.make_persistent_id(("row", &m.key));
    let to_named = who_is_to(cols, sent_view);
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let hovered = ui.rect_contains_pointer(r) && !ui.ctx().is_being_dragged(id) || resp.hovered();
    // Selected, its own message is; lit, any of its conversation: as the cards tell them apart.
    let selected = s.selection.contains(&m.key);
    let lit = selected || resp.dragged() || s.row_of_reading(&m.key, count);
    let unread = if count > 1 { unread_in_thread > 0 } else { !m.flags.seen };
    // What the sender check says about the sender, as the list's rows say it.
    let marks = if sent_view { quatrelle_engine::SenderMarks::default() } else { s.sender_marks(m) };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, lit, row_spoken(s, m, &marks, unread, to_named, cols, &style.names)));
    let p = ui.painter_at(r);
    // At rest, its ground (every other message's shade, when asked).
    let fill = if lit {
        t.accent_soft
    } else if hovered {
        t.hover_row
    } else {
        ground
    };
    p.rect_filled(r, 0.0, fill);
    if unread {
        p.rect_filled(Rect::from_min_size(r.min + vec2(1.0, 4.0), vec2(3.0, r.height() - 8.0)), 1.5, t.accent);
    }
    row_line(&p, t, r, 0.0);
    let two_lines = r.height() > 30.0;
    let line1 = if two_lines { r.min.y + 11.0 } else { r.center().y };
    let look = RowLook::of(s, t, m, style, unread, fill);
    let mut clicked_action = false;
    let marked = marks_without_who(cols);
    for &(c, x0, x1) in cols {
        let cell = Rect::from_x_y_ranges(r.min.x + x0..=r.min.x + x1, r.y_range());
        // Without its own column, what the sender check says leads this cell, before its words.
        let mut lead = 0.0;
        if marked == Some(c) {
            let left = cell.min.x + 6.0;
            if marks.warning || marks.scam.is_some() {
                lead += warning_mark(ui, &p, t, &resp, &marks, left, line1 - 7.5);
            }
            if marks.external {
                let w = external_galley(&p, t).size().x + 10.0;
                lead += external_mark(ui, &p, t, &resp, left + lead + w, line1 - 8.5) + 6.0;
            }
        }
        // Where the cell's words go.
        let mut words = cell.shrink2(vec2(6.0, 0.0));
        words.min.x = (words.min.x + lead).min(words.max.x);
        let text_cell = |p: &egui::Painter, text: String, color: Color32, size: f32| {
            let (text, rtl) = crate::bidi::shown(&text);
            let g = look.line(p, &text, size, color, None);
            let inner = words;
            let x = if rtl { (inner.max.x - g.size().x).max(inner.min.x) } else { inner.min.x };
            let (at, size) = (egui::pos2(x, line1 - g.size().y / 2.0), g.size());
            p.with_clip_rect(inner).galley(at, g, color);
            if if c == Col::Subject { look.strike_subject } else { look.strike } {
                strike(&p.with_clip_rect(inner), at, size, color);
            }
        };
        match c {
            Col::Check => {
                // Ticked while the message is selected (#358); a click ticks it in or out of the
                // selection, as Ctrl+click does, and opens nothing in its place.
                let at = egui::pos2(cell.center().x, line1);
                let room = ui.spacing().icon_width + 6.0;
                let cresp = ui.interact(Rect::from_center_size(at, vec2(room, room)), id.with("select"), Sense::click());
                paint_check(ui, at, &cresp, Some(selected));
                let name = tl!("Select this message");
                cresp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, selected, name));
                if cresp.clicked() {
                    clicked_action = true;
                    acts.push(tick(s, m));
                }
            }
            Col::Importance if m.importance != 0 => {
                let (mark, color) = if m.importance > 0 { ("!", t.danger) } else { ("↓", t.accent) };
                p.text(egui::pos2(cell.center().x, line1), egui::Align2::CENTER_CENTER, mark, theme::bold(13.0), color);
            }
            Col::Icon => {
                // What the message is or what was done with it, dim; red where it asks for
                // attention. The tip says everything true of it (no clickable area: the row's).
                if let Some(i) = s.list_icon(m, true) {
                    let at = Rect::from_center_size(egui::pos2(cell.center().x, line1), vec2(13.0, 13.0));
                    icons::paint(&p, at, icon_column::icon_of(i), icon_column::color_of(i, t));
                    if ui.rect_contains_pointer(cell) {
                        resp.clone().on_hover_text(icon_column::said(s, m));
                    }
                }
            }
            Col::Attach if m.has_attachments => {
                icons::paint(&p, Rect::from_center_size(egui::pos2(cell.center().x, line1), vec2(13.0, 13.0)), Icon::Attach, t.dim);
            }
            Col::Who if marks.warning || marks.scam.is_some() || marks.address || marks.external => {
                // The warning sign before the name, the External tag at the column's end, the
                // address between them after the name.
                let inner = cell.shrink2(vec2(6.0, 0.0));
                let mut left = inner.min.x;
                if marks.warning || marks.scam.is_some() {
                    left += warning_mark(ui, &p, t, &resp, &marks, left, line1 - 7.5);
                }
                let mut right = inner.max.x;
                let who = m.from.display().to_string();
                // The tag only where what tells more keeps its room: the name its nine twentieths
                // of the column, the address its domain at least. In a narrow column the tag took
                // it all and the name went (the row is still heard as External).
                let tag = external_galley(&p, t).size().x + 16.0;
                let name_w = look.line(&p, &who, 13.0, look.who, None).size().x.min(inner.width() * 0.45);
                let domain_w = match m.from.email.trim().rsplit_once('@') {
                    Some((_, domain)) if marks.address => p.layout_no_wrap(format!("<…@{domain}>"), theme::regular(12.5), t.dim).size().x + 6.0,
                    _ => 0.0,
                };
                if marks.external && right - left - tag >= name_w + domain_w {
                    right -= external_mark(ui, &p, t, &resp, right, line1 - 8.5) + 6.0;
                }
                let clip = p.with_clip_rect(Rect::from_x_y_ranges(left..=right.max(left), r.y_range()));
                if marks.address {
                    let top = line1 - look.line(&p, &who, 13.0, look.who, None).size().y / 2.0;
                    sender_with_address(ui, &clip, t, (left, right, top), &who, (&look, 13.0), m.from.email.trim(), count);
                } else {
                    let who = if count > 1 { format!("{who}  ({count})") } else { who };
                    let g = look.line(&p, &crate::bidi::shown(&who).0, 13.0, look.who, Some(right - left));
                    let (at, size) = (egui::pos2(left, line1 - g.size().y / 2.0), g.size());
                    clip.galley(at, g, look.who);
                    if look.strike {
                        strike(&clip, at, size, look.who);
                    }
                }
            }
            Col::Who => {
                let who = if to_named { addr::display_list(&m.to) } else { m.from.display().to_string() };
                let who = if count > 1 { format!("{who}  ({count})") } else { who };
                text_cell(&p, who, look.who, 13.0);
            }
            Col::Subject => {
                let subject = if m.subject.is_empty() { tl!("(no subject)").to_string() } else { m.subject.clone() };
                let color = look.subject;
                if s.has_draft_reply(m) {
                    // A reply waiting in Drafts: `[Draft]` before the subject.
                    let inner = words;
                    let g = draft_galley(&p, t, 12.5);
                    let rest = Rect::from_x_y_ranges(inner.min.x + g.size().x + 5.0..=inner.max.x, inner.y_range());
                    p.with_clip_rect(inner).galley(egui::pos2(inner.min.x, line1 - g.size().y / 2.0), g, t.danger);
                    let (text, _) = crate::bidi::shown(&subject);
                    let g = look.line(&p, &text, 13.0, color, None);
                    let (at, size) = (egui::pos2(rest.min.x, line1 - g.size().y / 2.0), g.size());
                    p.with_clip_rect(rest).galley(at, g, color);
                    if look.strike_subject {
                        strike(&p.with_clip_rect(rest), at, size, color);
                    }
                } else {
                    text_cell(&p, subject, color, 13.0);
                }
            }
            Col::Received => {
                let when = crate::i18n::date(&dates::full_time(m.received_at(), &s.clock));
                text_cell(&p, when, look.date, 12.0);
            }
            Col::To | Col::Cc | Col::Sent | Col::Folder | Col::Account | Col::Sensitivity | Col::Due | Col::Expires => {
                if let Some(said) = added_text(s, m, c) {
                    text_cell(&p, said, look.rest, 12.0);
                }
            }
            // Empty when the server didn't say (Microsoft Graph's mail), never "0 bytes".
            Col::Size if m.size == 0 => {}
            Col::Size => text_cell(&p, widgets::human_size(m.size as usize), look.rest, 12.0),
            // By name when asked (#356), as many as the column has room for; else a coloured
            // dot each and the first one's name.
            Col::Categories if s.prefs.category_names => {
                let span = (cell.min.x + 4.0, cell.max.x - 4.0);
                labels::category_labels(s, t, &p, m, span, line1 - labels::LABEL_H / 2.0, false);
            }
            Col::Categories => {
                let cats = s.categories_of(m);
                let mut x = cell.min.x + 6.0;
                for c in cats.iter().take(3) {
                    p.circle_filled(egui::pos2(x + 5.0, line1), 5.0, theme::category_color(c.color, t.dark));
                    x += 13.0;
                }
                if let Some(first) = cats.first() {
                    let g = p.layout_no_wrap(crate::i18n::category(&first.name).to_string(), theme::regular(12.0), t.dim);
                    p.with_clip_rect(cell.shrink2(vec2(4.0, 0.0))).galley(egui::pos2(x + 2.0, line1 - g.size().y / 2.0), g, t.dim);
                }
            }
            Col::Flag => {
                // Flag or unflag from the row, as Outlook's flag column; one marked complete
                // shows a tick there, and a click flags it again.
                let fr = Rect::from_center_size(egui::pos2(cell.center().x, line1), vec2(20.0, 20.0));
                let fresp = ui.interact(fr, id.with("flag"), Sense::click()).on_hover_text(tl!(if m.flags.flagged { "Unflag" } else { "Flag" }));
                let complete = m.flags.follow_up_complete();
                if complete && !fresp.hovered() {
                    icons::paint(&p, icons::centered(fr, 13.0), Icon::Done, t.dim);
                } else if m.flags.flagged || fresp.hovered() || hovered {
                    let color = if m.flags.flagged { t.flag } else { t.faint };
                    icons::paint(&p, icons::centered(fr, 13.0), Icon::Flag, color);
                }
                if fresp.clicked() {
                    clicked_action = true;
                    // As a card's button: with the others selected, or that message alone, what's
                    // selected and open kept.
                    acts.push(if selected {
                        Action::Run("mail.flag", json!({}))
                    } else {
                        Action::Run("list.rowAction", json!({"key": m.key.to_id(), "action": "flag"}))
                    });
                }
            }
            _ => {}
        }
    }
    // The preview under the sender and subject.
    let preview = preview_shown(s, m);
    if two_lines && !preview.is_empty() {
        let span = cols
            .iter()
            .filter(|(c, _, _)| matches!(c, Col::Who | Col::Subject))
            .fold((f32::MAX, 0.0f32), |(a, b), (_, x0, x1)| (a.min(*x0), b.max(*x1)));
        let inner = Rect::from_x_y_ranges(r.min.x + span.0 + 6.0..=r.min.x + span.1 - 6.0, r.y_range());
        let (preview, _) = crate::bidi::shown(&preview);
        let g = p.layout_no_wrap(preview.into_owned(), theme::regular(12.0), t.dim);
        p.with_clip_rect(inner).galley(egui::pos2(inner.min.x, r.min.y + 20.0), g, t.dim);
    }
    row_input(s, t, ui, &resp, id, m, selected, clicked_action, acts);
}

/// Where a row says what the sender check found when the sender has no column: before the
/// subject, else before the first column of words, so no choice of columns hides it.
fn marks_without_who(cols: &[(Col, f32, f32)]) -> Option<Col> {
    let has = |c: Col| cols.iter().any(|x| x.0 == c);
    if has(Col::Who) {
        return None;
    }
    if has(Col::Subject) { Some(Col::Subject) } else { cols.iter().map(|c| c.0).find(|c| !c.is_mark()) }
}

/// A row's preview as drawn: an Outbox message's says what became of it in the interface's
/// language (« Peut-être parti : … »); one found by what a file attached says shows the file and
/// its words; any other's is the message's own words.
pub(crate) fn preview_shown<'a>(s: &'a Session, m: &'a Summary) -> std::borrow::Cow<'a, str> {
    if let Some(e) = s.excerpt_of(&m.key) {
        return tf!("In {file}: {text}", file = e.file, text = e.text).into();
    }
    let preview = s.preview_of(m);
    if s.outbox_entry(&m.key).is_some() { crate::i18n::error(preview).into() } else { preview.into() }
}

/// What a message has in a column added to the table; none: its cell is empty.
pub(crate) fn added_text(s: &Session, m: &Summary, c: Col) -> Option<String> {
    let time = |at: i64| crate::i18n::date(&dates::full_time(at, &s.clock));
    let said = match c {
        Col::To => addr::display_list(&m.to),
        Col::Cc => addr::display_list(&m.cc),
        Col::Sent => time(m.date),
        Col::Folder => s.folder(&m.key.account, &m.key.folder).map_or_else(|| m.key.folder.clone(), |f| crate::i18n::folder(f).to_string()),
        Col::Account => account_short(s, &m.key.account)?,
        Col::Sensitivity if m.sensitivity != Default::default() => crate::dialogs::sensitivity_name(m.sensitivity).to_string(),
        Col::Due => crate::panes::tasks::short_day(s.follow_up_due(m)?),
        Col::Expires if m.expires != 0 => time(m.expires),
        _ => return None,
    };
    (!said.is_empty()).then_some(said)
}
