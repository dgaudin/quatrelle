// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message list as a table, as Outlook's: its columns (dragged wider or narrower, kept
//! with the settings), their headings that sort it, and its rows.

use super::*;

/// The table's headings, and its date headings.
pub(super) const TABLE_HEADER_H: f32 = 24.0;
pub(super) const TABLE_HEADING_H: f32 = 24.0;

/// A table row: one line, or two with the preview under the sender and subject.
pub(super) fn table_row_height(s: &Session) -> f32 {
    if s.prefs.show_preview && !s.prefs.compact { 40.0 } else { 26.0 }
}

/// The table's columns, as Outlook's: importance, attachment, sender (recipients in Sent),
/// subject, received, size, categories, flag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Col {
    Importance,
    Icon,
    Attach,
    Who,
    Subject,
    Received,
    Size,
    Categories,
    Flag,
}

/// The widths the table's columns were dragged to (`None`: as wide as it sets them), kept with
/// the app's settings. The subject takes what the others leave.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct ColumnWidths {
    pub who: Option<f32>,
    pub received: Option<f32>,
    pub size: Option<f32>,
    pub categories: Option<f32>,
}

/// Read leniently, width by width (#345): one that isn't a number, or is out of bounds, is
/// set aside or brought within them, and never takes the others with it.
impl<'de> serde::Deserialize<'de> for ColumnWidths {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let read = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
        let width = |k: &str| read.get(k).and_then(serde_json::Value::as_f64).map(|w| w as f32);
        Ok(ColumnWidths { who: width("who"), received: width("received"), size: width("size"), categories: width("categories") }.clamped())
    }
}

impl ColumnWidths {
    const WHO: (f32, f32) = (60.0, 600.0);
    const RECEIVED: (f32, f32) = (70.0, 320.0);
    const SIZE: (f32, f32) = (40.0, 160.0);
    const CATEGORIES: (f32, f32) = (50.0, 320.0);

    /// Within reason (a hand-edited or damaged setting can't hide a column).
    pub fn clamped(self) -> ColumnWidths {
        let c = |v: Option<f32>, (lo, hi): (f32, f32)| v.filter(|w| w.is_finite()).map(|w| w.clamp(lo, hi));
        ColumnWidths {
            who: c(self.who, Self::WHO),
            received: c(self.received, Self::RECEIVED),
            size: c(self.size, Self::SIZE),
            categories: c(self.categories, Self::CATEGORIES),
        }
    }

    /// The width a column's drag handle changes: the sender's by its right edge, the columns
    /// after the subject by their left edge.
    fn slot(&mut self, c: Col) -> Option<(&mut Option<f32>, (f32, f32), f32)> {
        match c {
            Col::Who => Some((&mut self.who, Self::WHO, 1.0)),
            Col::Received => Some((&mut self.received, Self::RECEIVED, -1.0)),
            Col::Size => Some((&mut self.size, Self::SIZE, -1.0)),
            Col::Categories => Some((&mut self.categories, Self::CATEGORIES, -1.0)),
            _ => None,
        }
    }
}

impl Col {
    /// The name a column that can be left out goes by (View › Add columns,
    /// `quatrelle_engine::LIST_COLUMNS`); the sender, subject and date are always there.
    fn name(self) -> Option<&'static str> {
        match self {
            Col::Importance => Some("importance"),
            Col::Icon => Some("icon"),
            Col::Attach => Some("attachments"),
            Col::Size => Some("size"),
            Col::Categories => Some("categories"),
            Col::Flag => Some("flag"),
            Col::Who | Col::Subject | Col::Received => None,
        }
    }
}

/// Each column's span from the row's left edge: the narrow and dated ones fixed (or as wide as
/// they were dragged), the sender and subject sharing the rest; size and categories go first
/// when the list is narrow. Those named in `hidden` are left out.
pub(super) fn columns(width: f32, w: &ColumnWidths, hidden: &std::collections::BTreeSet<String>) -> Vec<(Col, f32, f32)> {
    let shown = |c: Col| c.name().is_none_or(|n| !hidden.contains(n));
    let mut fixed_right = vec![(Col::Received, w.received.unwrap_or(156.0))];
    if width >= 620.0 && shown(Col::Size) {
        fixed_right.push((Col::Size, w.size.unwrap_or(64.0)));
    }
    if width >= 760.0 && shown(Col::Categories) {
        fixed_right.push((Col::Categories, w.categories.unwrap_or(110.0)));
    }
    if shown(Col::Flag) {
        fixed_right.push((Col::Flag, 26.0));
    }
    // The narrow ones at the left, after a margin.
    let mut out = Vec::new();
    let mut left = 8.0;
    for (c, cw) in [(Col::Importance, 18.0), (Col::Icon, 20.0), (Col::Attach, 20.0)] {
        if shown(c) {
            out.push((c, left, left + cw));
            left += cw;
        }
    }
    let right: f32 = fixed_right.iter().map(|(_, w)| w).sum();
    let rest = (width - left - right - 6.0).max(120.0);
    // The subject keeps 80 points whatever the sender's width.
    let who = w.who.unwrap_or((rest * 0.34).clamp(90.0, 260.0)).min((rest - 80.0).max(60.0));
    out.push((Col::Who, left, left + who));
    out.push((Col::Subject, left + who, left + rest));
    let mut x = left + rest;
    for (c, w) in fixed_right {
        out.push((c, x, x + w));
        x += w;
    }
    out
}

/// What a column's heading arranges the list by, when it does.
pub(super) fn column_arrange(c: Col, sent_view: bool) -> Option<quatrelle_engine::Arrange> {
    use quatrelle_engine::Arrange as A;
    match c {
        Col::Attach => Some(A::Attachments),
        Col::Who => Some(if sent_view { A::To } else { A::From }),
        Col::Subject => Some(A::Subject),
        Col::Received => Some(A::Date),
        Col::Size => Some(A::Size),
        Col::Flag => Some(A::Flag),
        Col::Importance => Some(A::Importance),
        Col::Categories => Some(A::Categories),
        Col::Icon => None,
    }
}

/// The table's headings: a click arranges the list by that column, again turns it round.
#[allow(clippy::too_many_arguments)]
pub(super) fn table_header(
    s: &Session,
    t: &theme::Tokens,
    ui: &mut Ui,
    cols: &[(Col, f32, f32)],
    sent_view: bool,
    widths: &mut ColumnWidths,
    acts: &mut Vec<Action>,
) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), TABLE_HEADER_H), Sense::hover());
    let p = ui.painter_at(r);
    bottom_line(&p, r, 0.0, t.border);
    for &(c, x0, x1) in cols {
        let cell = Rect::from_x_y_ranges(r.min.x + x0..=r.min.x + x1, r.y_range());
        let arrange = column_arrange(c, sent_view);
        let resp = ui.interact(cell, ui.scope_id().with(("col", c as u8)), if arrange.is_some() { Sense::click() } else { Sense::hover() });
        if arrange.is_some() && resp.hovered() {
            p.rect_filled(cell, 0.0, t.hover);
        }
        if x0 > 50.0 {
            p.line_segment([cell.left_top() + vec2(0.0, 5.0), cell.left_bottom() - vec2(0.0, 5.0)], egui::Stroke::new(1.0, t.border));
        }
        let active = arrange.is_some_and(|a| a == s.prefs.arrange);
        let label = match c {
            Col::Importance => "!".to_string(),
            Col::Icon | Col::Attach | Col::Flag => String::new(),
            Col::Who => tl!(if sent_view { "To" } else { "From" }).to_string(),
            Col::Subject => tl!("Subject").to_string(),
            Col::Received => tl!("Received").to_string(),
            Col::Size => tl!("Size").to_string(),
            Col::Categories => tl!("Categories").to_string(),
        };
        let color = if active { t.text } else { t.dim };
        match c {
            Col::Attach => icons::paint(&p, icons::centered(cell, 13.0), Icon::Attach, color),
            Col::Flag => icons::paint(&p, icons::centered(cell, 13.0), Icon::Flag, color),
            Col::Importance => {
                p.text(cell.center(), egui::Align2::CENTER_CENTER, label, theme::bold(12.0), color);
            }
            _ => {
                let font = if active { theme::bold(12.0) } else { theme::regular(12.0) };
                let g = p.layout_no_wrap(label, font, color);
                let w = g.size().x;
                p.with_clip_rect(cell.shrink2(vec2(4.0, 0.0))).galley(egui::pos2(cell.min.x + 6.0, cell.center().y - g.size().y / 2.0), g, color);
                if active {
                    let arrow = if s.prefs.reverse_sort { "▲" } else { "▼" };
                    p.text(
                        egui::pos2((cell.min.x + 12.0 + w).min(cell.max.x - 8.0), cell.center().y),
                        egui::Align2::LEFT_CENTER,
                        arrow,
                        theme::regular(9.0),
                        t.dim,
                    );
                }
            }
        }
        if let Some(a) = arrange
            && resp.on_hover_text(tf!("Arrange by: {field}", field = tl!(a.label()))).clicked()
        {
            if active {
                acts.push(Action::Run("view.reverseSort", json!({})));
            } else {
                acts.push(Action::Run("view.arrange", json!({"by": a.code()})));
            }
        }
    }
    // Above the headings (registered last, so it wins the hover at an edge).
    // The edges between headings resize the columns, dragged (a double-click sets it back).
    for &(c, x0, x1) in cols {
        let current = x1 - x0;
        let Some((slot, (lo, hi), sign)) = widths.slot(c) else { continue };
        let edge = r.min.x + if sign > 0.0 { x1 } else { x0 };
        let grip = Rect::from_x_y_ranges(edge - 3.0..=edge + 3.0, r.y_range());
        let resp =
            ui.interact(grip, ui.scope_id().with(("col-edge", c as u8)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if resp.dragged() {
            let dx = resp.drag_delta().x * sign;
            *slot = Some((slot.unwrap_or(current) + dx).clamp(lo, hi));
        }
        if resp.double_clicked() {
            *slot = None;
        }
        if resp.hovered() || resp.dragged() {
            p.line_segment([egui::pos2(edge, r.min.y + 3.0), egui::pos2(edge, r.max.y - 3.0)], egui::Stroke::new(2.0, t.accent));
        }
    }
}

/// A message as a table row: its cells in the columns, bold while unread.
#[allow(clippy::too_many_arguments)]
pub(super) fn table_row(
    s: &Session,
    t: &theme::Tokens,
    ui: &mut Ui,
    r: Rect,
    cols: &[(Col, f32, f32)],
    m: &Summary,
    (count, unread_in_thread): (usize, usize),
    sent_view: bool,
    ground: Color32,
    acts: &mut Vec<Action>,
) {
    let id = ui.make_persistent_id(("row", &m.key));
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let hovered = ui.rect_contains_pointer(r) && !ui.ctx().is_being_dragged(id) || resp.hovered();
    // A conversation's row stands for all of it: selected while the one message selected is
    // any of its own, as the list's rows say it.
    let selected = s.selection.contains(&m.key)
        || count > 1 && s.selection.len() == 1 && s.reading.as_ref().is_some_and(|r| s.selection.contains(&r.key) && r.thread.contains(&m.key));
    let unread = if count > 1 { unread_in_thread > 0 } else { !m.flags.seen };
    // What the sender check says about the sender, as the list's rows say it.
    let marks = if sent_view { quatrelle_engine::SenderMarks::default() } else { s.sender_marks(m) };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, row_spoken(s, m, &marks, unread, sent_view)));
    let p = ui.painter_at(r);
    // At rest, its ground (every other message's shade, when asked).
    let fill = if selected {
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
    let font = |size: f32| if unread { theme::bold(size) } else { theme::regular(size) };
    let mut clicked_action = false;
    for &(c, x0, x1) in cols {
        let cell = Rect::from_x_y_ranges(r.min.x + x0..=r.min.x + x1, r.y_range());
        let text_cell = |p: &egui::Painter, text: String, color: Color32, size: f32| {
            let (text, rtl) = crate::bidi::shown(&text);
            let g = p.layout_no_wrap(text.into_owned(), font(size), color);
            let inner = cell.shrink2(vec2(6.0, 0.0));
            let x = if rtl { (inner.max.x - g.size().x).max(inner.min.x) } else { inner.min.x };
            p.with_clip_rect(inner).galley(egui::pos2(x, line1 - g.size().y / 2.0), g, color);
        };
        match c {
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
                let name_w = p.layout_no_wrap(who.clone(), font(13.0), t.text).size().x.min(inner.width() * 0.45);
                let domain_w = match m.from.email.trim().rsplit_once('@') {
                    Some((_, domain)) if marks.address => p.layout_no_wrap(format!("<…@{domain}>"), theme::regular(12.5), t.dim).size().x + 6.0,
                    _ => 0.0,
                };
                if marks.external && right - left - tag >= name_w + domain_w {
                    right -= external_mark(ui, &p, t, &resp, right, line1 - 8.5) + 6.0;
                }
                let clip = p.with_clip_rect(Rect::from_x_y_ranges(left..=right.max(left), r.y_range()));
                if marks.address {
                    let top = line1 - p.layout_no_wrap(who.clone(), font(13.0), t.text).size().y / 2.0;
                    sender_with_address(ui, &clip, t, (left, right, top), &who, font(13.0), m.from.email.trim(), count);
                } else {
                    let who = if count > 1 { format!("{who}  ({count})") } else { who };
                    let g = widgets::one_line(ui, &crate::bidi::shown(&who).0, font(13.0), t.text, (right - left).max(1.0));
                    clip.galley(egui::pos2(left, line1 - g.size().y / 2.0), g, t.text);
                }
            }
            Col::Who => {
                let who = if sent_view { addr::display_list(&m.to) } else { m.from.display().to_string() };
                let who = if count > 1 { format!("{who}  ({count})") } else { who };
                text_cell(&p, who, t.text, 13.0);
            }
            Col::Subject => {
                let subject = if m.subject.is_empty() { tl!("(no subject)").to_string() } else { m.subject.clone() };
                let color = if unread { t.accent } else { t.text };
                if s.has_draft_reply(m) {
                    // A reply waiting in Drafts: `[Draft]` before the subject.
                    let inner = cell.shrink2(vec2(6.0, 0.0));
                    let g = draft_galley(&p, t, 12.5);
                    let rest = Rect::from_x_y_ranges(inner.min.x + g.size().x + 5.0..=inner.max.x, inner.y_range());
                    p.with_clip_rect(inner).galley(egui::pos2(inner.min.x, line1 - g.size().y / 2.0), g, t.danger);
                    let (text, _) = crate::bidi::shown(&subject);
                    let g = p.layout_no_wrap(text.into_owned(), font(13.0), color);
                    p.with_clip_rect(rest).galley(egui::pos2(rest.min.x, line1 - g.size().y / 2.0), g, color);
                } else {
                    text_cell(&p, subject, color, 13.0);
                }
            }
            Col::Received => {
                let when = crate::i18n::date(&dates::full_time(m.received_at(), &s.clock));
                text_cell(&p, when, if unread { t.accent } else { t.dim }, 12.0);
            }
            Col::Size => text_cell(&p, widgets::human_size(m.size as usize), t.dim, 12.0),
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
                    if !selected {
                        acts.push(Action::Run("list.select", json!({"key": m.key.to_id()})));
                    }
                    acts.push(Action::Run("mail.flag", json!({})));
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

/// A row's preview as drawn: an Outbox message's says what became of it in the interface's
/// language (« Peut-être parti : … »); any other's is the message's own words.
pub(super) fn preview_shown<'a>(s: &'a Session, m: &'a Summary) -> std::borrow::Cow<'a, str> {
    let preview = s.preview_of(m);
    if s.outbox_entry(&m.key).is_some() { crate::i18n::error(preview).into() } else { preview.into() }
}

#[cfg(test)]
mod column_tests {
    use super::*;

    /// Columns dragged keep their width; the subject takes the rest and keeps some; a damaged
    /// setting can't hide a column.
    #[test]
    fn dragged_columns_keep_their_width() {
        let width = |cols: &[(Col, f32, f32)], c: Col| cols.iter().find(|x| x.0 == c).map(|x| x.2 - x.1).unwrap_or(0.0);
        let plain = columns(900.0, &ColumnWidths::default(), &Default::default());
        assert_eq!(width(&plain, Col::Received), 156.0);
        let dragged = ColumnWidths { who: Some(300.0), received: Some(100.0), ..Default::default() };
        let cols = columns(900.0, &dragged, &Default::default());
        assert_eq!(width(&cols, Col::Who), 300.0);
        assert_eq!(width(&cols, Col::Received), 100.0);
        assert!(width(&cols, Col::Subject) > width(&plain, Col::Subject) - 300.0);
        // Too wide a sender for the list: the subject keeps 80 points.
        let cols = columns(500.0, &ColumnWidths { who: Some(600.0), ..Default::default() }, &Default::default());
        assert!(width(&cols, Col::Subject) >= 80.0);
        let bad = ColumnWidths { who: Some(-5.0), received: Some(f32::NAN), size: Some(1e9), categories: None }.clamped();
        assert_eq!((bad.who, bad.received, bad.size), (Some(60.0), None, Some(160.0)));
    }

    /// Saved widths a hand or a damaged disk changed are read width by width (#345): one that
    /// isn't a number is set aside alone, one too big for a float too, the rest brought within
    /// bounds; what isn't widths at all is none.
    #[test]
    fn hostile_saved_widths_are_read_one_by_one() {
        let read = |v: serde_json::Value| serde_json::from_value::<ColumnWidths>(v).unwrap();
        let w = read(serde_json::json!({"who": "wide", "received": 5000, "size": -5, "categories": 100, "later": [1, 2]}));
        assert_eq!(w, ColumnWidths { who: None, received: Some(320.0), size: Some(40.0), categories: Some(100.0) });
        assert_eq!(read(serde_json::json!({"who": 1e300, "size": null})), ColumnWidths::default());
        for odd in [serde_json::json!("zoe@studio.example"), serde_json::json!(42), serde_json::json!([200, 100])] {
            assert_eq!(read(odd), ColumnWidths::default());
        }
        let kept = ColumnWidths { who: Some(300.0), received: Some(100.0), size: None, categories: Some(80.0) };
        assert_eq!(read(serde_json::to_value(kept).unwrap()), kept, "saved and read back");
    }

    /// The icon column sits between the importance mark and the paperclip, and isn't a heading
    /// that arranges the list.
    #[test]
    fn the_icon_column_sits_between_importance_and_the_paperclip() {
        let cols = columns(900.0, &ColumnWidths::default(), &Default::default());
        assert_eq!(cols[..4].iter().map(|c| c.0).collect::<Vec<_>>(), [Col::Importance, Col::Icon, Col::Attach, Col::Who]);
        assert_eq!((cols[1].1, cols[1].2, cols[2].1, cols[2].2, cols[3].1), (26.0, 46.0, 46.0, 66.0, 66.0));
        assert_eq!(column_arrange(Col::Icon, false), None);
        let narrow = columns(500.0, &ColumnWidths { who: Some(600.0), ..Default::default() }, &Default::default());
        assert!(narrow.iter().find(|c| c.0 == Col::Subject).is_some_and(|c| c.2 - c.1 >= 80.0));
    }

    /// Columns left out (View › Add columns) aren't laid out, the sender taking their room at
    /// the left; the importance and categories headings arrange the list by them.
    #[test]
    fn columns_left_out_give_their_room() {
        let hidden = std::collections::BTreeSet::from(["importance", "icon", "size", "flag"].map(String::from));
        let cols = columns(900.0, &ColumnWidths::default(), &hidden);
        let has = |c: Col| cols.iter().any(|x| x.0 == c);
        assert!(!has(Col::Importance) && !has(Col::Icon) && !has(Col::Size) && !has(Col::Flag));
        assert!(has(Col::Attach) && has(Col::Categories) && has(Col::Who) && has(Col::Subject) && has(Col::Received));
        assert_eq!(cols[0], (Col::Attach, 8.0, 28.0));
        assert_eq!(cols[1].1, 28.0, "the sender starts after the paperclip");
        assert_eq!(column_arrange(Col::Importance, false), Some(quatrelle_engine::Arrange::Importance));
        assert_eq!(column_arrange(Col::Categories, false), Some(quatrelle_engine::Arrange::Categories));
    }
}
