// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message list: date headings, rows with avatar, sender, subject and preview, unread and
//! flag markers, hover actions, multi-select (Ctrl/Shift), drag to a folder, right-click menu.
//! Only visible rows are laid out, so long folders scroll smoothly.

use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use quatrelle_engine::model::{FolderRole, MessageKey, Summary, addr, dates};
use quatrelle_engine::{ListFilter, Row, SearchScope, Session};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme;
use crate::widgets;
use crate::{Action, Dialog, UiState};

/// The tops of the list's rows (date headings and messages), worked out again only when the
/// engine builds its rows again ([`Session::nav_structure`]: the list changed, the day turned) or
/// the row height changes. The rows themselves are the engine's, borrowed each frame: a big
/// folder's hundreds of thousands of rows were made again every frame, then each time it changed.
pub(crate) struct ListRows {
    key: (u64, u32),
    tops: Vec<f32>,
    /// The rows shaded when every other message is ([`banded`]), worked out with the tops.
    odd: Vec<bool>,
    total: f32,
    /// How many messages are over each row, and in all: what a screen reader says of its place.
    nth: Vec<u32>,
    messages: u32,
}

/// The id of a message's row.
fn row_id(ui: &Ui, m: &Summary) -> egui::Id {
    ui.make_persistent_id(("row", &m.key))
}

/// Which rows are shaded when every other message is (#352): the second, fourth… message under
/// each heading, its first plain, so a heading never puts two shaded or two plain messages
/// together; straight through a list without headings. By its place, a row keeps its shade as
/// the list scrolls.
fn banded(rows: &[Row]) -> Vec<bool> {
    let mut place = 0usize;
    rows.iter()
        .map(|r| match r {
            Row::Message { .. } => {
                place += 1;
                place.is_multiple_of(2)
            }
            Row::Header(_) | Row::Group(_) => {
                place = 0;
                false
            }
        })
        .collect()
}

/// A row's ground at rest, under the pointer's and the selection's: a tagged message on a wash
/// of its category's colour, when asked (#356); else every other message's shade when the list
/// is striped; else nothing.
fn row_ground(s: &Session, t: &theme::Tokens, m: &Summary, shaded: bool) -> Color32 {
    match labels::category_tint(s, t, m) {
        Some(tint) => tint,
        None if s.prefs.striped_list && shaded => theme::striped_row(t),
        None => Color32::TRANSPARENT,
    }
}

/// A row's ground `ground` (its rest), `hover` (0 to 1) of the way to the pointer's.
fn under_pointer(t: &theme::Tokens, ground: Color32, hover: f32) -> Color32 {
    if ground.a() == 0 { t.hover_row.gamma_multiply(hover) } else { crate::motion::mix(ground, t.hover_row, hover) }
}

/// What a dragged row carries.
pub struct DragKeys(pub Vec<MessageKey>);

impl DragKeys {
    /// Those still in the list: one may go while it's dragged (deleted from another device), and
    /// doesn't hold back the others.
    pub(crate) fn still_in(&self, s: &Session) -> DragKeys {
        DragKeys(self.0.iter().filter(|k| s.index_of(k).is_some()).cloned().collect())
    }

    /// The params of a command on the messages let go: each is named, those grabbed. A row not
    /// selected is dragged without a change to the selection (let go nowhere, the message read
    /// stays the one the keys act on), and the selection may change during the drag.
    pub(crate) fn onto(&self, mut params: serde_json::Value) -> serde_json::Value {
        params["keys"] = json!(self.0.iter().map(MessageKey::to_id).collect::<Vec<_>>());
        params
    }
}

mod age_bar;
mod arranging;
mod cards;
pub(crate) mod icon_column;
pub(crate) mod in_files;
mod labels;
mod looks;
mod spoken;
mod table;
use arranging::{arrange_menu, heading_row};
pub(crate) use cards::short_place;
use cards::{account_short, message_row};
use looks::RowLook;
pub(crate) use looks::RowStyles;
use spoken::{has_expired, row_spoken, strike};
use table::*;
pub(crate) use table::{Col, column_name};

const HEADER_H: f32 = 30.0;

fn row_height(s: &Session) -> f32 {
    match (s.prefs.compact, s.prefs.show_preview) {
        (true, _) => 50.0,
        (false, true) => 80.0,
        (false, false) => 62.0,
    }
}

pub fn show(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 10, top: 10, bottom: 6 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::view_title(s)).font(theme::bold(18.0)).color(t.text));
        });
        ui.add_space(4.0);
        if s.focus_split() {
            ui.horizontal(|ui| {
                for (other, label) in [(false, "Focused"), (true, "Other")] {
                    let on = s.focus_other == other;
                    let text = RichText::new(tl!(label)).color(if on { t.text } else { t.dim }).font(if on {
                        theme::bold(14.0)
                    } else {
                        theme::regular(14.0)
                    });
                    let r = ui.add(egui::Button::new(text).frame_when_inactive(false));
                    if on {
                        ui.painter().line_segment(
                            [pos2(r.rect.left() + 2.0, r.rect.bottom() + 1.0), pos2(r.rect.right() - 2.0, r.rect.bottom() + 1.0)],
                            egui::Stroke::new(2.0, t.accent),
                        );
                    }
                    if r.clicked() && !on {
                        acts.push(Action::Run("list.focusTab", json!({"value": if other { "other" } else { "focused" }})));
                    }
                }
            });
            ui.add_space(2.0);
        }
        ui.horizontal(|ui| {
            // How the list is arranged, kept at the right (as Outlook's "By Date" above its list):
            // the tabs wrap in what's left, so long words (Dutch, German…) never run into it.
            let arrange = tf!("By {field} ⏷", field = tl!(s.arrange().label()));
            let right = if s.search.is_none() {
                ui.painter().layout_no_wrap(arrange.clone(), egui::TextStyle::Small.resolve(ui.style()), t.dim).size().x + 54.0
            } else {
                0.0
            };
            let left_w = (ui.available_width() - right).max(120.0);
            ui.allocate_ui_with_layout(vec2(left_w, 22.0), egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                // The tabs, and a filter chosen from the Home tab's Filter menu when it's another.
                let shown: Vec<ListFilter> = ListFilter::ALL.into_iter().chain((!ListFilter::ALL.contains(&s.filter)).then_some(s.filter)).collect();
                for f in shown {
                    let on = s.filter == f;
                    let text = RichText::new(tl!(f.label())).color(if on { t.accent } else { t.dim }).font(if on {
                        theme::bold(12.5)
                    } else {
                        theme::regular(12.5)
                    });
                    let r = ui.add(egui::Button::new(text).frame_when_inactive(false));
                    if on {
                        ui.painter().line_segment(
                            [pos2(r.rect.left() + 4.0, r.rect.bottom()), pos2(r.rect.right() - 4.0, r.rect.bottom())],
                            egui::Stroke::new(2.0, t.accent),
                        );
                    }
                    if r.clicked() {
                        acts.push(Action::Run("list.filter", json!({"value": f.code()})));
                    }
                }
                // A Search Folder always looks everywhere: no scope to pick.
                if let Some((q, current)) = s.search.as_ref().filter(|_| s.open_search_folder_name().is_none()) {
                    ui.add_space(8.0);
                    ui.menu_button(RichText::new(format!("{} ▾", crate::scope_label(*current))).small(), |ui| {
                        for scope in SearchScope::ALL {
                            if ui.selectable_label(scope == *current, crate::scope_label(scope)).clicked() {
                                acts.push(Action::Run("search.run", json!({"query": q, "scope": scope.code()})));
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text(tl!("Look in"));
                }
            });
            if s.search.is_none() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let rev = s.reverse_sort();
                    if ui
                        .add(egui::Button::new(RichText::new(if rev { "↓" } else { "↑" }).color(t.dim)).frame_when_inactive(false))
                        .on_hover_text(tl!("Reverse sort"))
                        .clicked()
                    {
                        acts.push(Action::Run("view.reverseSort", json!({})));
                    }
                    let r = ui.add(egui::Button::new(RichText::new(arrange).color(t.dim).small()).frame_when_inactive(false));
                    // In the table, its columns too, for the keyboard (#345).
                    egui::Popup::menu(&r).show(|ui| arrange_menu(ui, s, s.list_as_table(), acts));
                });
            }
        });
    });
    let sep = ui.available_rect_before_wrap();
    ui.painter().line_segment([sep.left_top(), sep.right_top()], egui::Stroke::new(1.0, t.border));
    crate::dialogs::recover_link(s, &t, ui, acts);
    age_bar::show(s, &t, ui, acts);
    in_files::show(s, &t, ui, acts);
    let sent_view =
        matches!(s.view_role(), Some(FolderRole::Sent | FolderRole::Drafts | FolderRole::Outbox)) || s.view == quatrelle_engine::View::Outbox;
    // A table where the list is wide (see `Session::list_as_table`): its headings stay put above
    // the rows, sized as the rows are (the scroll bar's width aside).
    let table = s.list_as_table();
    let cols = columns(ui.available_width() - ui.spacing().scroll.bar_width - 2.0, &s.list_look(), s.prefs.checkbox_column, st.column_dragged);
    if table {
        table_header(s, &t, ui, &cols, sent_view, &mut st.column_dragged, acts);
    }

    // The row height differs between the table and the list (the fork's table keeps its own
    // heights), so the row cache is keyed on it too.
    let mh = if table { table_row_height(s) } else { row_height(s) };
    let hh = if table { TABLE_HEADING_H } else { HEADER_H };
    let unread = in_files::unread(s);
    let rows = s.rows();
    let key = (s.nav_structure(), mh.to_bits());
    if st.list_rows.as_ref().is_none_or(|c| c.key != key || c.tops.len() != rows.len()) {
        let mut tops = Vec::with_capacity(rows.len());
        let mut y = 0.0;
        let (mut nth, mut messages) = (Vec::with_capacity(rows.len()), 0u32);
        for r in rows {
            tops.push(y);
            nth.push(messages);
            if matches!(r, Row::Header(_) | Row::Group(_)) {
                y += hh;
            } else {
                y += mh;
                messages = messages.saturating_add(1);
            }
        }
        st.list_rows = Some(ListRows { key, tops, odd: banded(rows), total: y, nth, messages });
    }
    let Some(cached) = st.list_rows.take() else { return };
    st.row_styles.begin(s);
    let ListRows { tops, odd, total, nth, .. } = &cached;
    let (tops, total) = (tops.as_slice(), *total);
    if rows.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(60.0);
            let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            icons::paint(ui.painter(), r, if s.search.is_some() { Icon::Search } else { Icon::Inbox }, t.faint);
            ui.add_space(8.0);
            let msg = if s.search.as_ref().is_some_and(|(_, scope)| *scope == SearchScope::All) {
                tl!("No results. Try fewer words.")
            } else if s.search.is_some() {
                tl!("No results. Try fewer words, or search all folders.")
            } else if s.filter != ListFilter::All {
                tl!("Nothing matches this filter.")
            } else {
                tl!("All caught up: nothing in this folder.")
            };
            ui.label(RichText::new(msg).color(t.dim));
            ui.add_space(10.0);
            footer(s, &t, ui, unread, acts);
        });
        st.list_rows = Some(cached);
        return;
    }

    let scroll_to = if st.scroll_to_focus {
        st.scroll_to_focus = false;
        s.focus.as_ref().and_then(|k| s.row_index_of(k))
    } else {
        None
    };

    // After the last message: more on the server, or searching it (issue #4).
    let has_footer = s.more_on_server().is_some() || s.search.is_some();
    // A page (Page Up, Page Down): the rows shown at once, less one kept in view.
    st.list_page = ((ui.available_height() / mh.max(1.0)).floor() as u64).saturating_sub(1).max(1);
    crate::widgets::solid_scroll_bars(ui);
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("list").show_viewport(ui, |ui, viewport| {
        let footer_h = FOOTER_H + if s.search_is_cut() { CUT_H } else { 0.0 } + in_files::line_height(unread);
        ui.set_height(total + if has_footer { footer_h } else { 0.0 });
        let origin = ui.min_rect().min;
        let width = ui.available_width();
        crate::a11y::list(ui, tl!("Message list"), cached.messages);
        if let Some(ri) = scroll_to
            && let Some(&top) = tops.get(ri)
        {
            let r = Rect::from_min_size(origin + vec2(0.0, top), vec2(width, mh));
            ui.scroll_to_rect(r, None);
        }
        let first = tops.partition_point(|&top| top + mh < viewport.min.y);
        // The row the list's keys act on: the message's own, or its conversation's.
        let acted_on = s.focus.as_ref().and_then(|k| s.row_index_of(k));
        // Rows come without a preview when their source was downloaded ahead: worked out for
        // the rows drawn, after the frame.
        let previews = s.prefs.show_preview && !s.prefs.compact;
        for (i, row) in rows.iter().enumerate().skip(first) {
            let top = tops.get(i).copied().unwrap_or(0.0);
            if top > viewport.max.y {
                break;
            }
            match row {
                Row::Header(label) => {
                    let r = Rect::from_min_size(origin + vec2(0.0, top), vec2(width, hh));
                    heading_row(ui, s, &t, r, label, tl!(label), table, acts);
                }
                Row::Group(name) => {
                    let r = Rect::from_min_size(origin + vec2(0.0, top), vec2(width, hh));
                    let (shown, _) = crate::bidi::shown(name);
                    heading_row(ui, s, &t, r, name, shown.as_ref(), table, acts);
                }
                Row::Message { index, count, unread } => {
                    let Some(m) = s.list.get(*index) else { continue };
                    if s.source_wanted(m) && (previews || m.kind.is_unknown()) {
                        st.want_previews.push(m.key.clone());
                    }
                    if previews && s.excerpt_wanted(m) {
                        st.want_excerpts.push(m.clone());
                    }
                    let r = Rect::from_min_size(origin + vec2(0.0, top), vec2(width, mh));
                    let style = st.row_styles.of(s, m, if *count > 1 { *unread > 0 } else { !m.flags.seen });
                    let ground = match style.look.fill {
                        Some(c) => theme::category_wash(&t, theme::category_color(c, t.dark)),
                        None => row_ground(s, &t, m, odd.get(i).copied().unwrap_or(false)),
                    };
                    if table {
                        table_row(s, &t, ui, r, &cols, m, (*count, *unread), sent_view, ground, &style, acts);
                    } else {
                        message_row(s, &t, ui, r, m, (*count, *unread), sent_view, ground, &style, acts);
                    }
                    // The list's keys are the window's, no row has the keyboard: the one they act
                    // on is said to be where it is, so a screen reader reads each message gone to.
                    let id = row_id(ui, m);
                    crate::a11y::in_list(ui.ctx(), id, nth.get(i).copied().unwrap_or_default());
                    if acted_on == Some(i) {
                        crate::a11y::acted_on(ui.ctx(), id);
                    }
                }
            }
        }
        if has_footer && total < viewport.max.y {
            let r = Rect::from_min_size(origin + vec2(0.0, total), vec2(width, footer_h));
            ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(14.0, 8.0))), |ui| {
                ui.vertical_centered(|ui| footer(s, &t, ui, unread, acts));
            });
        }
    });
    st.list_rows = Some(cached);
}

/// The list's footer's height.
const FOOTER_H: f32 = 76.0;
/// What a search cut short says takes more of it, on three lines in a narrow list.
const CUT_H: f32 = 52.0;

/// What's past the list (issue #4): a folder's older mail on its server, to show more of; a
/// search's, to ask the servers for; and the messages whose files (`unread`) it can't tell of yet.
fn footer(s: &Session, t: &theme::Tokens, ui: &mut Ui, unread: Option<usize>, acts: &mut Vec<Action>) {
    in_files::line(s, t, ui, unread);
    if let Some((account, folder, n)) = s.more_on_server() {
        ui.label(RichText::new(tf!("{n} more on the server", n = n)).color(t.dim).small());
        let on_its_way = s.showing_more.as_ref().is_some_and(|(a, f)| *a == account && *f == folder);
        // The online archive's list fills by itself, as Outlook's does: its end in view asks for
        // the next page, with no button. Asked again a few seconds later when a page didn't come
        // (the server down), not at every frame.
        if s.in_online_archive(&account, &folder) {
            let id = ui.scope_id().with(("archive-fills", &account, &folder, n));
            let now = ui.input(|i| i.time);
            let asked: Option<f64> = ui.data(|d| d.get_temp(id));
            if !on_its_way && asked.is_none_or(|at| now - at > 5.0) {
                ui.data_mut(|d| d.insert_temp(id, now));
                acts.push(Action::Run("folder.more", json!({"account": account, "folder": folder})));
            }
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tl!("Getting them from the server…")).color(t.dim).small());
            });
            return;
        }
        if on_its_way {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tl!("Getting them from the server…")).color(t.dim).small());
            });
        } else if ui.button(tl!("Show more")).clicked() {
            acts.push(Action::Run("folder.more", json!({"account": account, "folder": folder})));
        }
        return;
    }
    if s.search.is_none() || s.accounts.iter().all(|a| a.is_local() || a.config.pop.is_some()) {
        return;
    }
    // A search by files' names checks what a server finds up to so many: said, as why a server
    // couldn't search is.
    if s.search_is_cut() {
        let said = tl!("The server found more than could be checked: older messages may be missing.");
        ui.add(egui::Label::new(RichText::new(said).color(t.warn).small()).wrap());
    }
    match &s.server_search {
        Some(ss) if Some(&ss.query) == s.search.as_ref().map(|(q, _)| q) => {
            if ss.pending > 0 {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tl!("Searching the server…")).color(t.dim).small());
                });
            } else {
                ui.label(RichText::new(tf!("The server found {n}", n = ss.found.len())).color(t.dim).small());
            }
            for e in ss.errors.iter().take(3) {
                ui.add(egui::Label::new(RichText::new(e).color(t.warn).small()).wrap());
            }
        }
        _ => {
            ui.label(RichText::new(tl!("Mail older than what's kept here is only on the server.")).color(t.dim).small());
            if ui.button(tl!("Search the server")).clicked() {
                acts.push(Action::Run("search.server", json!({})));
            }
        }
    }
}

/// A line along the bottom of `r`, on its last row of pixels. Drawn on the bottom edge itself, it
/// was put on the pixel below, outside the row it's clipped to: the line between two messages
/// never showed.
pub(super) fn bottom_line(p: &egui::Painter, r: Rect, inset: f32, color: Color32) {
    let ppp = p.pixels_per_point();
    let y = ((r.max.y * ppp).floor() - 0.5) / ppp;
    p.line_segment([pos2(r.min.x + inset, y), pos2(r.max.x - inset, y)], egui::Stroke::new(1.0, color));
}

/// The line between two messages: Outlook's, a little lighter, as the owner asked (29/10).
pub(super) fn row_line(p: &egui::Painter, t: &theme::Tokens, r: Rect, inset: f32) {
    bottom_line(p, r, inset, t.border.gamma_multiply(0.7));
}

/// `[Draft]` in red, as Outlook marks a message a reply waits for (in Drafts, or set aside).
fn draft_galley(p: &egui::Painter, t: &theme::Tokens, size: f32) -> std::sync::Arc<egui::Galley> {
    p.layout_no_wrap(tl!("[Draft]").to_string(), theme::regular(size), t.danger)
}

/// The External tag in a row, its right edge at `right` on the line from `top`: framed, small
/// and dim, its explanation under the pointer. Its width.
fn external_mark(ui: &Ui, p: &egui::Painter, t: &theme::Tokens, resp: &egui::Response, right: f32, top: f32) -> f32 {
    let eg = external_galley(p, t);
    let ew = eg.size().x + 10.0;
    let er = Rect::from_min_size(egui::pos2(right - ew, top), vec2(ew, 17.0));
    p.rect_stroke(er, 4.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    p.galley(er.center() - eg.size() / 2.0, eg, t.dim);
    if ui.rect_contains_pointer(er) {
        resp.clone().on_hover_text(tl!("This sender is outside your organisation."));
    }
    ew
}

/// The External tag's word, as a row draws it.
fn external_galley(p: &egui::Painter, t: &theme::Tokens) -> std::sync::Arc<egui::Galley> {
    p.layout_no_wrap(tl!("External").to_string(), theme::regular(11.0), t.dim)
}

/// The warning sign before a sender's name, from `left` on the line from `top`, its explanation
/// under the pointer. How far the name moves for it.
fn warning_mark(
    ui: &Ui,
    p: &egui::Painter,
    t: &theme::Tokens,
    resp: &egui::Response,
    marks: &quatrelle_engine::SenderMarks,
    left: f32,
    top: f32,
) -> f32 {
    let ir = Rect::from_min_size(egui::pos2(left, top), vec2(15.0, 15.0));
    icons::paint(p, ir, Icon::Warning, t.danger);
    if ui.rect_contains_pointer(ir) {
        let mut tip: Vec<String> = Vec::new();
        if marks.warning {
            tip.push(tl!("Check who sent it").to_string());
        }
        if let Some(score) = marks.scam {
            tip.push(crate::reading::scam_headline(score).to_string());
        }
        resp.clone().on_hover_text(tip.join("\n"));
    }
    19.0
}

/// The sender's name, then the address their mail really came from, dimmer, on the row's first
/// line between `left` and `right` (`at`: left, right, top). The address is what tells, so it's
/// laid out first, cut to its domain when it doesn't fit (`<…@example.com>`); the name keeps up
/// to nine twentieths of the room, so a short line still says who. A conversation's count
/// follows the address.
#[allow(clippy::too_many_arguments)]
fn sender_with_address(
    ui: &Ui,
    p: &egui::Painter,
    t: &theme::Tokens,
    at: (f32, f32, f32),
    who: &str,
    (look, size): (&RowLook, f32),
    email: &str,
    count: usize,
) {
    let (left, right, top) = at;
    let room = (right - left).max(1.0);
    let more = if count > 1 { format!("  ({count})") } else { String::new() };
    let font = theme::regular(12.5);
    let name_w = look.line(p, who, size, look.who, None).size().x;
    // `max` last: `clamp` would panic on a room under a point and a half.
    let cap = (room - name_w.min(room * 0.45) - 6.0).min(room * 0.7).max(1.0);
    let full = format!("<{email}>{more}");
    let fits = p.layout_no_wrap(full.clone(), font.clone(), t.dim).size().x <= cap;
    let address = match email.rsplit_once('@') {
        Some((_, domain)) if !fits => format!("<…@{domain}>{more}"),
        _ => full,
    };
    let ag = widgets::one_line(ui, &address, font, t.dim, cap);
    let aw = ag.size().x;
    let who_g = look.line(p, who, size, look.who, Some(room - aw - 6.0));
    let (nw, named) = (who_g.size().x, who_g.size());
    // The address in the middle of the name's line (it's a little smaller).
    let lift = (who_g.size().y - ag.size().y) / 2.0;
    p.galley(egui::pos2(left, top), who_g, look.who);
    if look.strike {
        strike(p, egui::pos2(left, top), named, look.who);
    }
    p.galley(egui::pos2(left + nw + 6.0, top + lift.max(0.0)), ag, t.dim);
}

/// A row's message in or out of the selection: Ctrl+click, or its checkbox. In place of a message
/// on no row of its own, read from the reading pane's conversation.
fn tick(s: &Session, m: &Summary) -> Action {
    if s.chosen_off_rows() { Action::Open(m.key.clone()) } else { Action::Run("list.select", json!({"key": m.key.to_id(), "add": true})) }
}

/// What a row does with the pointer, in cards and in the table alike: a click opens it (Ctrl
/// adds it to the selection, Shift selects up to it), a double-click opens it in a window (a
/// draft carries on being written), a drag takes it to a folder, a right-click gives its menu.
#[allow(clippy::too_many_arguments)]
fn row_input(
    s: &Session,
    t: &theme::Tokens,
    ui: &mut Ui,
    resp: &egui::Response,
    id: egui::Id,
    m: &Summary,
    selected: bool,
    clicked_action: bool,
    acts: &mut Vec<Action>,
) {
    if resp.clicked() && !clicked_action {
        let mods = ui.input(|i| i.modifiers);
        // Shift: from the anchor to here (with Ctrl, added to what's selected); Ctrl: this one in
        // or out (issue #26).
        if mods.shift {
            acts.push(Action::Run("list.selectRange", json!({"key": m.key.to_id(), "add": (mods.command || mods.ctrl) && !s.chosen_off_rows()})));
        } else if mods.command || mods.ctrl {
            acts.push(tick(s, m));
        } else {
            acts.push(Action::Open(m.key.clone()));
        }
    }
    if resp.double_clicked() {
        // Drafts carry on being written; other mail opens in a window of its own.
        if s.view_role() == Some(FolderRole::Drafts) || m.flags.draft {
            acts.push(Action::Run("draft.edit", json!({"key": m.key.to_id()})));
        } else {
            acts.push(Action::Run("message.popOut", json!({"key": m.key.to_id()})));
        }
    }
    if resp.drag_started() {
        resp.dnd_set_drag_payload(DragKeys(s.row_acts_on(&m.key)));
    }
    if resp.dragged() {
        // Those grabbed: a folded conversation's are all its messages.
        let n = egui::DragAndDrop::payload::<DragKeys>(ui.ctx()).map_or(1, |p| p.0.len());
        let attaching = if n == 1 { tl!("Attach 1 message").to_string() } else { tf!("Attach {n} messages", n = n) };
        crate::reading::dragged::note_label(ui.ctx(), attaching.clone());
        // Out of the main window, the window under the pointer says it (upstream #438).
        if crate::reading::dragged::label_in_main(ui.ctx()) {
            // Over a message being written, the drag attaches them to it instead (issue #270).
            let attach = crate::reading::dragged::over_message(ui.ctx());
            egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id.with("drag"), egui::PopupAnchor::Pointer).show(|ui| {
                // On one line, however near the window's edge.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                ui.label(if attach {
                    attaching
                } else if let Some(said) = super::nav::dropping::drop_label(ui.ctx()) {
                    said
                } else if n == 1 {
                    tl!("Move 1 message").to_string()
                } else {
                    tf!("Move {n} messages", n = n)
                });
            });
        }
    }
    let key = m.key.clone();
    let flags = m.flags.clone();
    let (subject, sender) = (m.subject.clone(), m.from.email.clone());
    let menu = |ui: &mut Ui| {
        // (Its message chosen by itself: the menu is the row's.)
        if !s.selection.contains(&key) || s.is_chosen_alone() {
            acts.push(Action::Run("list.select", json!({"key": key.to_id()})));
        }
        // Each command with its icon before it, as Outlook's menu shows them.
        let item = |ui: &mut Ui, acts: &mut Vec<Action>, icon: Icon, label: &str, act: Action| {
            if ui.button((widgets::menu_icon(Some(icon)), label)).clicked() {
                acts.push(act);
                ui.close();
            }
        };
        item(ui, acts, Icon::PopOut, tl!("Open in new window"), Action::Run("message.popOut", json!({"key": key.to_id()})));
        ui.separator();
        // One of several selected: answering and printing are for one message (they failed, or
        // asked where to save a PDF and then said nothing is open); greyed, as Outlook's.
        let several = s.selection.contains(&key) && s.selection.len() > 1;
        let (again, again_label, take_up) = crate::dialogs::again_item(s, &key);
        for (icon, label, act) in [
            (Icon::Reply, tl!("Reply"), Action::Run("mail.reply", json!({}))),
            (Icon::ReplyAll, tl!("Reply all"), Action::Run("mail.replyAll", json!({}))),
            (Icon::Forward, tl!("Forward"), Action::Run("mail.forward", json!({}))),
            (again, tl!(again_label), take_up),
            (Icon::Print, tl!("Quick print"), Action::QuickPrint),
        ] {
            if ui.add_enabled(!several, egui::Button::new((widgets::menu_icon(Some(icon)), label))).clicked() {
                acts.push(act);
                ui.close();
            }
        }
        if s.talk_can_chat() {
            let reply = egui::Button::new((widgets::menu_icon(Some(Icon::Talk)), tl!("Reply by Talk")));
            if ui.add_enabled(!several, reply).clicked() {
                acts.push(Action::Run("talk.replyByTalk", json!({"intro": crate::panes::talk::link_intro()})));
                ui.close();
            }
        }
        // Both under one line: the menu is as long as a small window already. (The browser saves
        // emails alone.)
        if s.jmap_only {
            item(ui, acts, Icon::File, tl!("Save as email (.eml)…"), Action::SaveSelected);
        } else {
            ui.menu_button((widgets::menu_icon(Some(Icon::File)), tl!("Save As")), |ui| {
                item(ui, acts, Icon::Inbox, tl!("Save as email (.eml)…"), Action::SaveSelected);
                item(ui, acts, Icon::Inbox, tl!("Save as Outlook message (.msg)…"), Action::SaveSelectedAsMsg);
            });
        }
        ui.separator();
        item(
            ui,
            acts,
            if flags.seen { Icon::Unread } else { Icon::Read },
            tl!(if flags.seen { "Mark as unread" } else { "Mark as read" }),
            Action::Run(if flags.seen { "mail.markUnread" } else { "mail.markRead" }, json!({})),
        );
        ui.menu_button((widgets::menu_icon(Some(Icon::Flag)), tl!("Follow up")), |ui| crate::organize::follow_up_menu(ui, s, t, acts, None));
        ui.menu_button((widgets::menu_icon(Some(Icon::Steps)), tl!("Quick steps")), |ui| crate::quick_steps_menu(ui, s, acts));
        super::policy::policy_menu(ui, s, acts, super::policy::PolicyFor::Mail(&key));
        ui.separator();
        // Mail of the online archive (or a selection with some in it) is only read: what moves or
        // deletes it is greyed, as in the ribbon.
        let locked = s.read_only_folder(&key.account, &key.folder) || s.selection_read_only();
        let change = |ui: &mut Ui, acts: &mut Vec<Action>, icon: Icon, label: &str, act: Action| {
            if ui.add_enabled(!locked, egui::Button::new((widgets::menu_icon(Some(icon)), label))).clicked() {
                acts.push(act);
                ui.close();
            }
        };
        change(ui, acts, Icon::Move, tl!("Move to…"), Action::Dialog(Dialog::move_to()));
        // Copied from the online archive too: it is only read.
        if ui.button((widgets::menu_icon(Some(Icon::Copy)), tl!("Copy to folder…"))).clicked() {
            acts.push(Action::Dialog(Dialog::copy_to()));
            ui.close();
        }
        change(ui, acts, Icon::Archive, tl!("Archive"), Action::Run("mail.archive", json!({})));
        change(ui, acts, Icon::Junk, tl!("Report junk"), Action::Run("mail.junk", json!({})));
        ui.add_enabled_ui(!locked, |ui| {
            ui.menu_button((widgets::menu_icon(Some(Icon::Junk)), tl!("Junk")), |ui| crate::junk_menu(ui, s, acts));
        });
        change(ui, acts, Icon::Ignore, tl!("Ignore"), Action::Run("mail.ignore", json!({})));
        change(ui, acts, Icon::Delete, tl!("Delete"), Action::delete_mail(ui));
        ui.separator();
        // Find related, as Outlook's: the conversation, or everything from the sender.
        ui.menu_button((widgets::menu_icon(Some(Icon::Search)), tl!("Find related")), |ui| {
            crate::organize::find_related(ui, &subject, &sender, acts)
        });
        crate::organize::context_items(ui, s, t, acts, flags.pinned());
        ui.separator();
        // View › View message source, as the reading pane's ⋯ has it (issue #27).
        // "View" as a menu says it (in French « Afficher », not the ribbon tab's « Affichage »).
        let view = crate::i18n::tc("menu", "View");
        ui.menu_button((widgets::menu_icon(Some(Icon::Bcc)), view), |ui| {
            item(ui, acts, Icon::File, tl!("View message source"), Action::Run("message.source", json!({"key": key.to_id()})));
        });
    };
    resp.context_menu(|ui| widgets::tall_menu(ui, menu));
    // Reply actions need the message open; not one of several selected, which the menu acts on
    // all of (opening it selected it alone: Delete took only that one).
    let one_of_several = selected && s.selection.len() > 1;
    if resp.secondary_clicked() && !one_of_several && s.reading.as_ref().is_none_or(|r| r.key != m.key) {
        acts.push(Action::Open(m.key.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(index: usize) -> Row {
        Row::Message { index, count: 1, unread: 0 }
    }

    /// The second, fourth… message under each heading shaded, its first plain; straight through
    /// a list without headings.
    #[test]
    fn every_other_message_under_a_heading_is_shaded() {
        let rows = [Row::Header("Today"), message(0), message(1), message(2), Row::Group("Zoe".into()), message(3), message(4)];
        assert_eq!(banded(&rows), [false, false, true, false, false, false, true]);
        let plain: Vec<Row> = (0..5).map(message).collect();
        assert_eq!(banded(&plain), [false, true, false, true, false]);
        assert!(banded(&[]).is_empty());
    }
}
