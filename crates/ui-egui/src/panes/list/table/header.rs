// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The table's headings: a click arranges the list by a column, a drag between two makes one
//! wider or narrower, a heading dragged moves its column (#358), a right-click chooses them.

use super::*;

/// The table's headings: a click arranges the list by that column, again turns it round, with
/// an arrow saying which way; a heading dragged moves its column (#358); a right-click, on a
/// heading or beside them, chooses the columns (#345).
#[allow(clippy::too_many_arguments)]
pub(crate) fn table_header(
    s: &Session,
    t: &theme::Tokens,
    ui: &mut Ui,
    cols: &[(Col, f32, f32)],
    sent_view: bool,
    dragging: &mut Option<(Col, f32)>,
    acts: &mut Vec<Action>,
) {
    let sent_view = who_is_to(cols, sent_view);
    let (r, beside) = ui.allocate_exact_size(vec2(ui.available_width(), TABLE_HEADER_H), Sense::click());
    widgets::named(ui, &beside, tl!("Columns"), true, None);
    beside.context_menu(|ui| columns_menu(ui, s, acts));
    let p = ui.painter_at(r);
    bottom_line(&p, r, 0.0, t.border);
    let mut moved = None;
    let mut before: Option<Col> = None;
    for &(c, x0, x1) in cols {
        let cell = Rect::from_x_y_ranges(r.min.x + x0..=r.min.x + x1, r.y_range());
        let arrange = column_arrange(c, sent_view);
        let resp = ui.interact(cell, ui.scope_id().with(("col", c as u8)), Sense::click_and_drag());
        if resp.dragged() || resp.drag_stopped() {
            moved = Some((c, resp.drag_stopped()));
        }
        if arrange.is_some() && resp.hovered() || resp.dragged() {
            p.rect_filled(cell, 0.0, t.hover);
        }
        // A line between two headings, none between two marks' (as Outlook's).
        if before.is_some_and(|b| !(b.is_mark() && c.is_mark())) {
            p.line_segment([cell.left_top() + vec2(0.0, 5.0), cell.left_bottom() - vec2(0.0, 5.0)], egui::Stroke::new(1.0, t.border));
        }
        before = Some(c);
        let active = arrange.filter(|a| *a == s.arrange());
        // Which way the list runs by it: its own order (names A to Z, the newest, the biggest
        // or the flagged first), or turned round.
        let ascending = active.map(|a| rising(a) != s.reverse_sort());
        let name = column_name(c, sent_view);
        // To a screen reader each heading is a button: its name, and how the list is sorted by it.
        let said = match ascending {
            Some(true) => tf!("{column}, sorted ascending", column = name),
            Some(false) => tf!("{column}, sorted descending", column = name),
            None => name.to_string(),
        };
        if c == Col::Check {
            check_heading(s, ui, &resp, cell, acts);
        } else {
            widgets::named(ui, &resp, &said, true, None);
        }
        let color = if active.is_some() { t.text } else { t.dim };
        match c {
            Col::Attach => icons::paint(&p, icons::centered(cell, 13.0), Icon::Attach, color),
            Col::Flag => icons::paint(&p, icons::centered(cell, 13.0), Icon::Flag, color),
            Col::Icon | Col::Check => {}
            Col::Importance => {
                p.text(cell.center(), egui::Align2::CENTER_CENTER, "!", theme::bold(12.0), color);
            }
            _ => {
                let font = if active.is_some() { theme::bold(12.0) } else { theme::regular(12.0) };
                let g = p.layout_no_wrap(name.to_string(), font, color);
                let w = g.size().x;
                p.with_clip_rect(cell.shrink2(vec2(4.0, 0.0))).galley(egui::pos2(cell.min.x + 6.0, cell.center().y - g.size().y / 2.0), g, color);
                if let Some(up) = ascending {
                    p.text(
                        egui::pos2((cell.min.x + 12.0 + w).min(cell.max.x - 8.0), cell.center().y),
                        egui::Align2::LEFT_CENTER,
                        if up { "▲" } else { "▼" },
                        theme::regular(9.0),
                        t.dim,
                    );
                }
            }
        }
        resp.context_menu(|ui| {
            // Moved without the mouse too, a place at a time (#358).
            for (words, later) in [(tl!("Move left"), false), (tl!("Move right"), true)] {
                let to = step(cols, c, later);
                if ui.add_enabled(to.is_some(), egui::Button::new(words).frame(false)).clicked() {
                    if let Some(to) = to {
                        acts.push(order_action(s, &to));
                    }
                    ui.close();
                }
            }
            if c != Col::Subject && ui.button(tl!("Remove this column")).clicked() {
                acts.push(Action::Run("view.column", json!({"name": c.code(), "on": false})));
                ui.close();
            }
            ui.separator();
            columns_menu(ui, s, acts);
        });
        if let Some(a) = arrange
            && resp.on_hover_text(tf!("Arrange by: {field}", field = tl!(a.label()))).clicked()
        {
            if active.is_some() {
                acts.push(Action::Run("view.reverseSort", json!({})));
            } else {
                acts.push(Action::Run("view.arrange", json!({"by": a.code()})));
            }
        }
    }
    if let Some((c, let_go)) = moved {
        moving(s, t, ui, &p, r, cols, c, let_go, acts);
    }
    // Above the headings (registered last, so it wins the hover at an edge).
    // The edges between headings resize the columns, dragged (a double-click sets it back): a
    // column before the subject by its right edge, one after it by its left (the subject gives
    // way).
    let subject = cols.iter().find(|x| x.0 == Col::Subject).map_or(f32::MAX, |x| x.1);
    for &(c, x0, x1) in cols {
        let current = x1 - x0;
        let Some((lo, hi)) = quatrelle_engine::column_bounds(c.code()) else { continue };
        let sign = if x1 <= subject { 1.0 } else { -1.0 };
        let edge = r.min.x + if sign > 0.0 { x1 } else { x0 };
        let grip = Rect::from_x_y_ranges(edge - 3.0..=edge + 3.0, r.y_range());
        let resp =
            ui.interact(grip, ui.scope_id().with(("col-edge", c as u8)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, column_name(c, sent_view)));
        if resp.dragged() {
            let dx = resp.drag_delta().x * sign;
            let now = dragging.filter(|d| d.0 == c).map_or(current, |d| d.1);
            *dragging = Some((c, (now + dx).clamp(f32::from(lo), f32::from(hi))));
        }
        if resp.drag_stopped()
            && let Some((_, w)) = dragging.take()
        {
            acts.push(Action::Run("view.columnWidth", json!({"name": c.code(), "width": w})));
        }
        if resp.double_clicked() {
            acts.push(Action::Run("view.columnWidth", json!({"name": c.code(), "width": null})));
        }
        if resp.hovered() || resp.dragged() {
            p.line_segment([egui::pos2(edge, r.min.y + 3.0), egui::pos2(edge, r.max.y - 3.0)], egui::Stroke::new(2.0, t.accent));
        }
    }
}

/// A column's name, in the interface's language: in its heading, to a screen reader, in the
/// columns menu.
pub(crate) fn column_name(c: Col, sent_view: bool) -> &'static str {
    match c {
        Col::Check => tl!("Checkboxes"),
        Col::Importance => tl!("Importance"),
        Col::Icon => tl!("Message icon"),
        Col::Attach => tl!("Attachments"),
        Col::Who => tl!(if sent_view { "To" } else { "From" }),
        Col::Subject => tl!("Subject"),
        Col::Received => tl!("Received"),
        Col::Size => tl!("Size"),
        Col::Categories => tl!("Categories"),
        Col::Flag => tl!("Flag status"),
        Col::To => tl!("To"),
        Col::Cc => tl!("Cc"),
        Col::Sent => tl!("Sent on"),
        Col::Folder => tl!("In folder"),
        Col::Account => tl!("Account"),
        Col::Sensitivity => tl!("Sensitivity"),
        Col::Due => tl!("Due date"),
        Col::Expires => tl!("Expires"),
    }
}

/// The checkboxes' heading (#358): ticked while every message is selected, half while some are
/// (by count: the list can be long), empty while none; a click selects them all, or none once
/// they all are. A screen reader hears a checkbox, the half state too.
fn check_heading(s: &Session, ui: &Ui, resp: &egui::Response, cell: Rect, acts: &mut Vec<Action>) {
    let every = !s.list.is_empty() && s.selection.len() >= s.list.len();
    let state = if every {
        Some(true)
    } else if s.selection.is_empty() {
        Some(false)
    } else {
        None
    };
    paint_check(ui, cell.center(), resp, state);
    let all = tl!("Select all");
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, every, all));
    if state.is_none() {
        ui.ctx().accesskit_node_builder(resp.id, |n| n.set_toggled(egui::accesskit::Toggled::Mixed));
    }
    if resp.clicked() {
        acts.push(Action::Run(if every { "list.selectNone" } else { "list.selectAll" }, json!({})));
    }
}

/// Whether the list arranged by `a`, not turned round, runs ascending: names A to Z (and what a
/// message is, mail first), and the first due or to expire; the date, the size, the flag, the paperclip and the importance run
/// from the most (the newest, the biggest, flagged…) down.
fn rising(a: quatrelle_engine::Arrange) -> bool {
    use quatrelle_engine::Arrange as A;
    match a {
        A::From | A::To | A::Cc | A::Subject | A::Categories | A::Account | A::Folder | A::Type | A::Due | A::Expires => true,
        A::Date | A::Sent | A::Size | A::Flag | A::Attachments | A::Importance | A::Sensitivity => false,
    }
}

/// The table's columns, each shown or left out (as View › Add columns, in the order they stand),
/// Reset column widths (#345) and Reset column order (#358): the header's right-click menu, and
/// the list's By Date menu's Columns, for the keyboard.
pub(crate) fn columns_menu(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    crate::dialogs::mail_column_menu(ui, s, acts);
    ui.separator();
    let look = s.list_look();
    if ui.add_enabled(!look.widths.is_empty(), egui::Button::new(tl!("Reset column widths")).frame(false)).clicked() {
        acts.push(Action::Run("view.columnWidth", json!({"reset": true})));
        ui.close();
    }
    if ui.add_enabled(!look.order.is_empty(), egui::Button::new(tl!("Reset column order")).frame(false)).clicked() {
        acts.push(Action::Run("view.columnOrder", json!({"reset": true})));
        ui.close();
    }
}

/// A column being moved by its heading (#358): while dragged, a line where it would go; let go,
/// the new order kept. It goes between the two headings the pointer is between.
#[allow(clippy::too_many_arguments)]
fn moving(
    s: &Session,
    t: &theme::Tokens,
    ui: &Ui,
    p: &egui::Painter,
    r: Rect,
    cols: &[(Col, f32, f32)],
    col: Col,
    let_go: bool,
    acts: &mut Vec<Action>,
) {
    let Some(at) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let x = at.x - r.min.x;
    let others: Vec<(Col, f32, f32)> = cols.iter().copied().filter(|o| o.0 != col).collect();
    let slot = others.iter().filter(|o| (o.1 + o.2) / 2.0 < x).count();
    if let_go {
        let mut order: Vec<Col> = others.iter().map(|o| o.0).collect();
        order.insert(slot.min(order.len()), col);
        if order.iter().ne(cols.iter().map(|o| &o.0)) {
            acts.push(order_action(s, &order));
        }
        return;
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let edge = match slot.checked_sub(1).and_then(|i| others.get(i)) {
        Some(before) => before.2,
        None => others.first().map_or(0.0, |o| o.1),
    };
    let x = r.min.x + edge;
    p.line_segment([pos2(x, r.top() + 3.0), pos2(x, r.bottom() - 3.0)], egui::Stroke::new(2.0, t.accent));
}

/// The columns laid out with `col` a place to the right (`later`) or the left of where it is;
/// `None` at the end it would go past.
fn step(cols: &[(Col, f32, f32)], col: Col, later: bool) -> Option<Vec<Col>> {
    let mut order: Vec<Col> = cols.iter().map(|c| c.0).collect();
    let at = order.iter().position(|c| *c == col)?;
    let to = if later { at.checked_add(1).filter(|t| *t < order.len())? } else { at.checked_sub(1)? };
    order.swap(at, to);
    Some(order)
}

/// The columns laid out in their new order `laid`, as an order to keep: each takes the place of
/// one laid out before, in turn; those not laid out (left out, or out of a narrow list) keep
/// theirs.
fn order_action(s: &Session, laid: &[Col]) -> Action {
    let mut next = laid.iter();
    let order: Vec<&str> = s
        .list_look()
        .columns()
        .into_iter()
        .map(|code| match Col::from_code(code) {
            Some(c) if laid.contains(&c) => next.next().map_or(code, |n| n.code()),
            _ => code,
        })
        .collect();
    Action::Run("view.columnOrder", json!({"order": order}))
}
