// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The calendar's side pane: a month (or several) to jump around in, then the calendars in their
//! groups; and beside the mail, Outlook's To-Do bar.

use std::collections::{HashMap, HashSet};

use super::*;

mod menu;
mod todo_bar;

pub(crate) use menu::{color_menu, group_refusal_text, refusal_text};
pub use todo_bar::todo_bar;
pub(crate) use todo_bar::{Part, peek_part};

/// The side pane: a month to jump around in, then the calendars.
pub fn nav(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    crate::widgets::solid_scroll_bars(ui);
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("calendar-nav").show(ui, |ui| {
        months(s, st, ui, acts);
        ui.add_space(8.0);
        let several = s.accounts.iter().map(|a| s.ordered_calendars(&a.config.id).len()).sum::<usize>() > 1;
        // The calendars in groups, as Outlook's: this user's own, the groups kept on the server
        // (a team's…), then those opened by their owner's address; a shared mailbox's own
        // calendar sits under its name, in the folder pane's order (issue #1).
        let sections = s.pane_sections();
        let mut groups: Vec<(String, Vec<_>)> = vec![(tl!("My calendars").to_string(), Vec::new())];
        let mut at: HashMap<String, usize> = HashMap::from([(tl!("My calendars").to_lowercase(), 0)]);
        let mut shared = Vec::new();
        // Each account's in the order the user gave them (the server's for the others).
        for a in &s.accounts {
            for c in s.ordered_calendars(&a.config.id) {
                if c.id.starts_with("shared:") {
                    if section_key(&sections, a, c).is_some() {
                        if let Some((_, list)) = groups.first_mut() {
                            list.push((a, c));
                        }
                    } else if !c.group.is_empty() {
                        let key = c.group.to_lowercase();
                        match at.get(&key) {
                            Some(&i) => {
                                if let Some((_, list)) = groups.get_mut(i) {
                                    list.push((a, c));
                                }
                            }
                            None => {
                                groups.push((c.group.clone(), vec![(a, c)]));
                                at.insert(key, groups.len() - 1);
                            }
                        }
                    } else {
                        shared.push((a, c));
                    }
                } else if c.group.is_empty() {
                    if let Some((_, list)) = groups.first_mut() {
                        list.push((a, c));
                    }
                } else {
                    let key = c.group.to_lowercase();
                    match at.get(&key) {
                        Some(&i) => {
                            if let Some((_, list)) = groups.get_mut(i) {
                                list.push((a, c));
                            }
                        }
                        None => {
                            groups.push((c.group.clone(), vec![(a, c)]));
                            at.insert(key, groups.len() - 1);
                        }
                    }
                }
            }
        }
        // The groups the server keeps, in its order: one with no calendar left still has its
        // header, as in Outlook; groups the server didn't name come after, in the order met.
        let mut order: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut group_owner: HashMap<String, &quatrelle_engine::AccountState> = HashMap::new();
        for a in &s.accounts {
            if let Some(p) = s.pim.get(&a.config.id) {
                for g in &p.calendar_groups {
                    let key = g.to_lowercase();
                    if !g.is_empty() && seen.insert(key.clone()) {
                        order.push(g.clone());
                        group_owner.insert(key, a);
                    }
                }
            }
        }
        for g in &order {
            let key = g.to_lowercase();
            at.entry(key).or_insert_with(|| {
                groups.push((g.clone(), Vec::new()));
                groups.len() - 1
            });
        }
        let order_at: HashMap<String, usize> = order.iter().enumerate().map(|(i, g)| (g.to_lowercase(), i)).collect();
        let mut middle = groups.split_off(1.min(groups.len()));
        middle.sort_by_key(|(name, _)| order_at.get(&name.to_lowercase()).copied().unwrap_or(usize::MAX));
        groups.extend(middle);
        groups.push((tl!("Shared calendars").to_string(), shared));
        // An account with calendars removed from the list and none of its own left in My
        // calendars keeps its heading there: they're brought back from its menu.
        let bare: Vec<&quatrelle_engine::AccountState> = s
            .accounts
            .iter()
            .filter(|a| !s.removed_calendars(&a.config.id).is_empty())
            .filter(|a| {
                !groups
                    .first()
                    .is_some_and(|(_, list)| list.iter().any(|(x, c)| x.config.id == a.config.id && section_key(&sections, a, c).is_none()))
            })
            .collect();
        for (n, (title, list)) in groups.iter().enumerate() {
            let from_server = order_at.contains_key(&title.to_lowercase());
            if list.is_empty() && !from_server && (n > 0 || bare.is_empty()) {
                continue;
            }
            let account_key = list.first().map(|(a, _)| a.config.id.as_str()).unwrap_or("");
            let fold_key = if n == 0 {
                "calendar:my".to_string()
            } else if from_server {
                format!("{account_key}/{title}")
            } else {
                "calendar:shared".to_string()
            };
            let open = !s.prefs.folded_calendar_groups.contains(&fold_key);
            let shown: Vec<bool> = list.iter().map(|(a, c)| s.calendar_shown(&a.config.id, &c.id)).collect();
            let all = !shown.is_empty() && shown.iter().all(|x| *x);
            let some = shown.iter().any(|x| *x);
            let mut show_all = false;
            let header = ui.horizontal(|ui| {
                let tick = group_tick(ui, all, some, &t);
                let tip = if all { tl!("Hide") } else { tl!("Show") };
                widgets::named(ui, &tick, tip, true, Some(all));
                if tick.on_hover_text(tip).clicked() {
                    show_all = true;
                }
                let (r, arrow) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::click());
                widgets::named(ui, &arrow, tl!("Calendars"), true, Some(open));
                let ink = if arrow.hovered() { t.text } else { t.dim };
                icons::paint(ui.painter(), icons::centered(r, 11.0), if open { Icon::ChevronDown } else { Icon::ChevronRight }, ink);
                let title_resp =
                    ui.add(egui::Label::new(RichText::new(title).font(theme::bold(13.0)).color(t.text)).selectable(false)).interact(Sense::click());
                widgets::named(ui, &title_resp, title, true, Some(open));
                (arrow, title_resp)
            });
            if show_all {
                for (a, c) in list {
                    if s.calendar_shown(&a.config.id, &c.id) != !all {
                        acts.push(Action::Run("calendar.show", json!({"account": a.config.id, "calendar": c.id, "shown": !all})));
                    }
                }
                if !list.is_empty() && !all {
                    acts.push(Action::Run("calendar.sideBySide", json!({"on": true})));
                }
            }
            if header.inner.0.clicked() || header.inner.1.clicked() {
                acts.push(Action::Run("calendar.groupFold", json!({"group": fold_key, "folded": open})));
            }
            // A calendar dragged onto a group's header moves there; the header says it will take
            // it. Only the server's groups take a calendar: My and Shared calendars are theirs.
            if from_server {
                if header.response.dnd_hover_payload::<DragCalendar>().is_some() {
                    ui.painter().rect_stroke(header.response.rect, 4.0, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
                }
                if let Some(d) = dropped::<DragCalendar>(&header.response)
                    && !d.group.eq_ignore_ascii_case(title)
                {
                    acts.push(Action::Run("calendar.moveTo", json!({"account": d.account, "calendar": d.calendar, "group": title})));
                }
                group_drag(s, &t, ui, &header.response, title, acts);
            }
            if open {
                ui.indent(("calendar-group", title), |ui| {
                    let mut last: Option<String> = None;
                    for (a, c) in list {
                        if sections.len() > 1 {
                            let key = section_key(&sections, a, c).unwrap_or_else(|| a.config.id.clone());
                            if last.as_deref() != Some(key.as_str()) {
                                section_heading(s, &t, ui, &key, acts);
                                last = Some(key);
                            }
                        }
                        let to = if from_server {
                            Some(title.as_str())
                        } else if n == 0 {
                            Some("")
                        } else {
                            None
                        };
                        calendar_row(s, &t, ui, a, c, to, acts);
                    }
                    if n == 0 {
                        for a in &bare {
                            section_heading(s, &t, ui, &a.config.id, acts);
                        }
                    }
                });
            }
            // One account, no heading of its own: My calendars has its menu.
            if n == 0
                && sections.len() <= 1
                && let Some(a) = list.first().map(|(a, _)| *a).or_else(|| bare.first().copied())
            {
                header.response.context_menu(|ui| menu::account_menu(ui, s, a, acts));
                header.inner.1.context_menu(|ui| menu::account_menu(ui, s, a, acts));
            }
            // A group the server keeps has its own menu.
            let group_account = list.first().map(|(a, _)| *a).or_else(|| group_owner.get(&title.to_lowercase()).copied());
            if let Some(a) = group_account {
                header.response.context_menu(|ui| menu::group_menu(ui, s, a, title, acts));
                header.inner.1.context_menu(|ui| menu::group_menu(ui, s, a, title, acts));
            }
        }
        // Each in a column of its own, or all together (Outlook's side-by-side view).
        if several {
            ui.add_space(4.0);
            let mut on = s.prefs.calendars_side_by_side;
            if ui.checkbox(&mut on, tl!("Side by side")).on_hover_text(tl!("Day and week show each calendar in a pane of its own")).changed() {
                acts.push(Action::Run("calendar.sideBySide", json!({"on": on})));
            }
        }
        // Outlook's Open Calendar: someone's calendar shared with an Exchange account.
        if s.accounts.iter().any(|a| a.config.graph.is_some() || a.config.ews.is_some()) {
            ui.add_space(6.0);
            if ui.link(RichText::new(tl!("Open shared calendar…")).small()).clicked() {
                acts.push(Action::Dialog(Dialog::open_calendars()));
            }
        }
        // Outlook's Add Calendar › From Internet (issue #7).
        if !s.accounts.is_empty() {
            ui.add_space(4.0);
            if ui.link(RichText::new(tl!("Subscribe to a calendar…")).small()).clicked() {
                acts.push(Action::Dialog(Dialog::SubscribeCalendar { url: String::new(), name: String::new(), google: None, error: None }));
            }
        }
        // A calendar that can't be read as its account is connected says so, with a way to show
        // it (upstream #420).
        for a in &s.accounts {
            if let Some(way) = s.calendar_way(&a.config.id) {
                not_synced(ui, &t, &a.config.id, &a.config.email, way, acts);
            }
        }
    });
}

/// "The calendar of zoe@gmail.com isn't synced — Show it here… · Hide" (upstream #420).
fn not_synced(ui: &mut Ui, t: &Tokens, account: &str, email: &str, way: quatrelle_engine::CalendarWay, acts: &mut Vec<Action>) {
    ui.add_space(8.0);
    egui::Frame::new().fill(t.hover).corner_radius(4.0).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(tf!("The calendar of {email} isn't synced", email = email)).color(t.dim).small()).wrap());
        ui.horizontal_wrapped(|ui| {
            if ui.link(RichText::new(tl!("Show it here…")).small()).clicked() {
                acts.push(Action::Dialog(match way {
                    quatrelle_engine::CalendarWay::Graph => Dialog::GraphCalendar { account: account.into(), email: email.into() },
                    quatrelle_engine::CalendarWay::PrivateAddress => {
                        Dialog::SubscribeCalendar { url: String::new(), name: email.into(), google: Some(account.into()), error: None }
                    }
                }));
            }
            if ui.link(RichText::new(tl!("Hide")).small()).clicked() {
                acts.push(Action::Run("calendar.keepLocal", json!({"account": account})));
            }
        });
    });
}

/// What a group's header dragged in the side pane carries.
struct DragGroup {
    account: String,
    group: String,
}

/// A group's header dragged onto another's of the same account takes its place, as Outlook's
/// pane moves a group: a line says where, and the move goes a step at a time, as Move up and
/// Move down take it (Exchange keeps one place per group). A group the server can't order, or
/// one Outlook keeps itself, isn't picked up.
fn group_drag(s: &Session, t: &Tokens, ui: &mut Ui, header: &egui::Response, title: &str, acts: &mut Vec<Action>) {
    let Some((account, order)) = s
        .pim
        .iter()
        .find(|(_, p)| p.calendar_groups.iter().any(|g| g.eq_ignore_ascii_case(title)))
        .map(|(a, p)| (a.clone(), p.calendar_groups.clone()))
    else {
        return;
    };
    let at = |g: &str| order.iter().position(|x| x.eq_ignore_ascii_case(g));
    let resp = header.interact(Sense::DRAG);
    if resp.drag_started() && s.calendar_group_order(&account, title).is_ok() {
        resp.dnd_set_drag_payload(DragGroup { account: account.clone(), group: title.to_string() });
    }
    if let Some(d) = resp.dnd_hover_payload::<DragGroup>()
        && d.account == account
        && !d.group.eq_ignore_ascii_case(title)
        && let (Some(from), Some(to)) = (at(&d.group), at(title))
    {
        // Moving down, it goes after this one; moving up, before it.
        let y = if from < to { resp.rect.bottom() } else { resp.rect.top() };
        ui.painter().line_segment([egui::pos2(resp.rect.left(), y), egui::pos2(resp.rect.right(), y)], egui::Stroke::new(2.0, t.accent));
    }
    if let Some(d) = dropped::<DragGroup>(&resp)
        && d.account == account
        && let (Some(from), Some(to)) = (at(&d.group), at(title))
        && from != to
    {
        for _ in 0..from.abs_diff(to) {
            acts.push(Action::Run("calendar.group.move", json!({"account": d.account, "group": d.group, "up": to < from})));
        }
    }
}

/// What a calendar dragged in the side pane carries.
struct DragCalendar {
    account: String,
    calendar: String,
    group: String,
    opened: bool,
}

/// What was dropped on `resp`, if it is a `T` (asking for the wrong type loses a drop for the
/// right one, as egui's `dnd_release_payload` takes the payload before trying its type).
fn dropped<T: std::any::Any + Send + Sync>(resp: &egui::Response) -> Option<std::sync::Arc<T>> {
    if egui::DragAndDrop::has_payload_of_type::<T>(&resp.ctx) { resp.dnd_release_payload::<T>() } else { None }
}

/// A tick for a group's header: all its calendars shown, some, or none. A click shows them all,
/// or hides them all.
fn group_tick(ui: &mut Ui, all: bool, some: bool, t: &Tokens) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::click());
    if all {
        ui.painter().rect_filled(r, 3.0, t.accent);
        let p = |x: f32, y: f32| pos2(r.min.x + r.width() * x, r.min.y + r.height() * y);
        ui.painter().line_segment([p(0.22, 0.52), p(0.42, 0.72)], egui::Stroke::new(1.8, egui::Color32::WHITE));
        ui.painter().line_segment([p(0.42, 0.72), p(0.78, 0.3)], egui::Stroke::new(1.8, egui::Color32::WHITE));
    } else if some {
        ui.painter().rect_filled(r, 3.0, t.accent.gamma_multiply(0.45));
        let y = r.center().y;
        ui.painter().line_segment([pos2(r.min.x + 3.0, y), pos2(r.max.x - 3.0, y)], egui::Stroke::new(1.8, egui::Color32::WHITE));
    } else {
        ui.painter().rect_stroke(r.shrink(0.5), 3.0, egui::Stroke::new(1.5, t.dim), egui::StrokeKind::Inside);
    }
    resp
}

/// The mailbox a calendar belongs to, when it's a shared mailbox the folder pane opens
/// (`<account>|<address>`).
pub(super) fn section_key(
    sections: &[quatrelle_engine::PaneSection],
    a: &quatrelle_engine::AccountState,
    c: &quatrelle_engine::model::pim::CalendarInfo,
) -> Option<String> {
    let owner = c.id.strip_prefix("shared:")?.to_ascii_lowercase();
    let key = format!("{}|{owner}", a.config.id);
    sections.iter().any(|x| x.key == key).then_some(key)
}

/// A mailbox's name above its calendars, with the icon of a shared one; an account's has its
/// right-click menu ([`menu::account_menu`]).
pub(super) fn section_heading(s: &Session, t: &Tokens, ui: &mut Ui, key: &str, acts: &mut Vec<Action>) {
    let (shared, name) = match key.split_once('|') {
        Some((_, mailbox)) => (true, mailbox.to_string()),
        None => (false, s.account(key).map(|a| a.config.email.clone()).unwrap_or_else(|| key.to_string())),
    };
    ui.add_space(4.0);
    let row = ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
        if shared {
            icons::paint(ui.painter(), r.expand(3.0), Icon::People, t.dim);
        } else if let Some(a) = s.account(key) {
            ui.painter().circle_filled(r.center(), 4.0, theme::account_color(a.config.color));
        }
        // Not selectable: a right click on the name opens the account's menu.
        ui.add(egui::Label::new(RichText::new(name).font(theme::bold(12.0)).color(t.dim)).truncate().selectable(false));
    });
    if !shared && let Some(a) = s.account(key) {
        let resp = row.response.interact(Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, a.config.email.as_str()));
        resp.context_menu(|ui| menu::account_menu(ui, s, a, acts));
    }
}

/// A calendar's name as the side pane has it: on one line, without control or bidi characters.
fn shown_name(c: &quatrelle_engine::model::pim::CalendarInfo) -> String {
    if c.id == quatrelle_engine::model::pim::LOCAL {
        return tl!("Calendar").to_string();
    }
    quatrelle_engine::model::pim::teams::one_line(&c.name)
}

/// A calendar in the side pane: ticked (in its colour) when shown, a click on the box hides or
/// shows it; its right-click menu ([`menu`]) shows it alone, colours, makes, renames, removes
/// from the list, deletes and moves it, closes someone else's and reads again or removes one
/// subscribed to by its link (issue #7).
pub(super) fn calendar_row(
    s: &Session,
    t: &Tokens,
    ui: &mut Ui,
    a: &quatrelle_engine::AccountState,
    c: &quatrelle_engine::model::pim::CalendarInfo,
    to: Option<&str>,
    acts: &mut Vec<Action>,
) {
    let shared = c.id.strip_prefix("shared:").map(str::to_string);
    let shown = s.calendar_shown(&a.config.id, &c.id);
    // Subscribed to by its link: where it's read from, and how that went.
    let web = s.pim.get(&a.config.id).and_then(|p| p.subscribed.iter().find(|w| w.id == c.id));
    let row = ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::click());
        // In the colour chosen on this computer, when there's one; else as the server has it.
        let chosen = s.chosen_color(&a.config.id, &c.id).is_some();
        let c32 = color(if chosen { s.calendar_color(a, c) } else { c.color }, t);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, shown, shown_name(c)));
        if shown {
            ui.painter().rect_filled(r, 3.0, c32);
            let p = |x: f32, y: f32| pos2(r.min.x + r.width() * x, r.min.y + r.height() * y);
            ui.painter().line_segment([p(0.22, 0.52), p(0.42, 0.72)], egui::Stroke::new(1.8, egui::Color32::WHITE));
            ui.painter().line_segment([p(0.42, 0.72), p(0.78, 0.3)], egui::Stroke::new(1.8, egui::Color32::WHITE));
        } else {
            ui.painter().rect_stroke(r.shrink(0.5), 3.0, egui::Stroke::new(1.5, c32), egui::StrokeKind::Inside);
        }
        let tip = if shown { tl!("Shown: click to hide it") } else { tl!("Hidden: click to show it") };
        if resp.on_hover_text(tip).clicked() {
            acts.push(Action::Run("calendar.show", json!({"account": a.config.id, "calendar": c.id, "shown": !shown})));
        }
        let name = shown_name(c);
        let tip = match (&shared, s.pim.get(&a.config.id)) {
            // A shared mailbox's calendar comes with the mailbox; only one opened by hand closes.
            (Some(owner), Some(p)) if !p.shared.iter().any(|x| x.eq_ignore_ascii_case(owner)) => {
                tf!("Shared mailbox {address}, opened by {email}", address = owner, email = a.config.email)
            }
            (Some(_), _) => tf!("Shared with you, opened from {account}", account = a.config.email),
            (None, _) => match web {
                Some(w) => {
                    let state = match &w.error {
                        Some(e) => tf!("Couldn't be read: {error}", error = e),
                        None if w.fetched == 0 => tl!("Reading it…").to_string(),
                        None => tf!("Read {time}", time = crate::i18n::date(&dates::list_time(w.fetched, &s.clock))),
                    };
                    format!("{}\n{state}", w.url)
                }
                None => a.config.email.clone(),
            },
        };
        // What follows the name is kept room for first: a name cut to the row's whole width put it
        // past the pane's edge, and the pane then couldn't be narrower than its longest row.
        let after = if web.is_some_and(|w| w.error.is_some()) {
            Some((tl!("couldn't be read"), t.danger))
        } else if c.read_only {
            Some((tl!("read-only"), t.faint))
        } else {
            None
        };
        let room = after.map_or(0.0, |(text, color)| {
            let font = egui::TextStyle::Small.resolve(ui.style());
            ui.painter().layout_no_wrap(text.to_string(), font, color).size().x + ui.spacing().item_spacing.x
        });
        ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - room).max(24.0));
            // Not selectable: a right click on the name opens the calendar's menu.
            ui.add(egui::Label::new(RichText::new(name).color(t.text)).truncate().selectable(false)).on_hover_text(tip);
        });
        if let Some((text, color)) = after {
            ui.label(RichText::new(text).color(color).small());
        }
    });
    // Opened by hand from its owner's address (a shared mailbox's comes with the mailbox).
    let opened = shared.filter(|email| s.pim.get(&a.config.id).is_some_and(|p| p.shared.iter().any(|x| x.eq_ignore_ascii_case(email))));
    let extra = menu::Extra { web: web.is_some(), opened };
    let resp = row.response.interact(Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, shown_name(c)));
    if resp.drag_started() {
        resp.dnd_set_drag_payload(DragCalendar {
            account: a.config.id.clone(),
            calendar: c.id.clone(),
            group: c.group.clone(),
            opened: extra.opened.is_some(),
        });
    }
    // A calendar dragged onto a row goes just above it or just below it, as Outlook's pane
    // inserts it, a line saying where: in the row's group (an empty title: My Calendars), moved
    // there when it's another. Shared calendars aren't a group to move to.
    if let Some(to) = to {
        let below = |resp: &egui::Response| resp.ctx.pointer_hover_pos().is_some_and(|p| p.y > resp.rect.center().y);
        if let Some(d) = resp.dnd_hover_payload::<DragCalendar>()
            && d.account == a.config.id
            && d.calendar != c.id
        {
            let y = if below(&resp) { resp.rect.bottom() } else { resp.rect.top() };
            ui.painter().line_segment([egui::pos2(resp.rect.left(), y), egui::pos2(resp.rect.right(), y)], egui::Stroke::new(2.0, t.accent));
        }
        if let Some(d) = dropped::<DragCalendar>(&resp) {
            let same = if to.is_empty() { d.group.is_empty() } else { d.group.eq_ignore_ascii_case(to) };
            // Someone else's opened by their address goes into a server's group, not My Calendars.
            if d.account == a.config.id && (same || !d.opened || !to.is_empty()) {
                acts.push(Action::Run(
                    "calendar.place",
                    json!({"account": d.account, "calendar": d.calendar, "target": c.id, "after": below(&resp)}),
                ));
            }
        }
    }
    resp.context_menu(|ui| menu::calendar_menu(ui, s, a, c, &extra, acts));
}

/// The months of the side pane, one under another (Outlook's date navigator, pulled down for
/// more), and a grip under them to drag for more or fewer.
pub(super) fn months(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let shown = st.mini_month.unwrap_or_else(|| {
        let (y, m, _) = civil_from_days(s.cal_day());
        y * 12 + i64::from(m) - 1
    });
    let count = s.prefs.calendar_months.clamp(1, 6);
    for k in 0..i64::from(count) {
        if k > 0 {
            ui.add_space(8.0);
        }
        mini_month(s, st, ui, acts, shown, shown + k, k == 0);
    }
    // The grip: dragged down, one more month for each month's height; up, one fewer.
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::click_and_drag());
    let c = if resp.hovered() || resp.dragged() { t.dim } else { t.border };
    ui.painter().line_segment([pos2(r.center().x - 14.0, r.center().y), pos2(r.center().x + 14.0, r.center().y)], egui::Stroke::new(2.0, c));
    let resp = resp.on_hover_text(tl!("Drag down to show more months")).on_hover_cursor(egui::CursorIcon::ResizeVertical);
    if resp.drag_started() {
        st.months_drag = 0.0;
    }
    if resp.dragged() {
        st.months_drag += resp.drag_delta().y;
        let step = 170.0;
        if st.months_drag > step && count < 6 {
            st.months_drag -= step;
            acts.push(Action::Run("calendar.months", json!({"count": count + 1})));
        } else if st.months_drag < -step && count > 1 {
            st.months_drag += step;
            acts.push(Action::Run("calendar.months", json!({"count": count - 1})));
        }
    }
    resp.context_menu(|ui| {
        for n in 1..=6u8 {
            let label = if n == 1 { tl!("1 month").to_string() } else { tf!("{n} months", n = n) };
            if ui.radio(count == n, label).clicked() {
                acts.push(Action::Run("calendar.months", json!({"count": n})));
                ui.close();
            }
        }
    });
}

/// A row of a small month, from the side lines start at: the right in a language read from there.
fn month_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let add = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        add(ui);
    };
    if crate::i18n::current().rtl() {
        let row = vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), add);
    } else {
        ui.horizontal(add);
    }
}

/// A small month (`month`: months since year 0): click a day to show it. The first of them has
/// the arrows that move them all (`shown` is the first one's month).
pub(super) fn mini_month(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>, shown: i64, month: i64, arrows: bool) {
    mini_month_to(s, st, ui, acts, shown, month, arrows, false);
}

/// [`mini_month`], a click on a day opening the calendar there when `open` (from the mail).
#[allow(clippy::too_many_arguments)]
pub(super) fn mini_month_to(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>, shown: i64, month: i64, arrows: bool, open: bool) {
    let t = st.tokens;
    let (y, m) = (month.div_euclid(12), u32::try_from(month.rem_euclid(12) + 1).unwrap_or(1));
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tf!("{month} {year}", month = crate::i18n::tc("month", MONTHS.get(m as usize - 1).copied().unwrap_or("")), year = y))
                .font(theme::bold(13.0))
                .color(t.text),
        );
        if !arrows {
            return;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::tiny_icon_button(ui, Icon::ChevronRight, "Next month", &t).clicked() {
                st.mini_month = Some(shown + 1);
            }
            if widgets::tiny_icon_button(ui, Icon::ChevronLeft, "Previous month", &t).clicked() {
                st.mini_month = Some(shown - 1);
            }
        });
    });
    let gutter = if s.prefs.calendar_look.week_numbers { WEEK_NUMBER_W } else { 0.0 };
    let w = ((ui.available_width() - gutter - 4.0) / 7.0).clamp(20.0, 34.0);
    month_row(ui, |ui| {
        if gutter > 0.0 {
            ui.allocate_exact_size(vec2(gutter, 18.0), Sense::hover());
        }
        for d in week_names(s) {
            let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, weekday_letter(d), theme::regular(11.0), t.faint);
        }
    });
    let first = days_from_civil(y, m, 1);
    let start = s.clock.week_of(first);
    let (sel0, sel1) = s.cal_days();
    let now = today(s);
    for week in 0..6 {
        month_row(ui, |ui| {
            if gutter > 0.0 {
                let (r, _) = ui.allocate_exact_size(vec2(gutter, 22.0), Sense::hover());
                let number = dates::row_week(start + week * 7).to_string();
                ui.painter().text(r.center(), Align2::CENTER_CENTER, number, theme::regular(11.0), t.faint);
            }
            for i in 0..7 {
                let d = start + week * 7 + i;
                let (r, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
                let (_, dm, dd) = civil_from_days(d);
                super::day_said(&resp, d, None, d >= sel0 && d < sel1);
                if d >= sel0 && d < sel1 && s.cal_mode != CalMode::Month {
                    ui.painter().rect_filled(r.shrink(1.0), 4.0, t.accent_soft);
                }
                if d == now {
                    ui.painter().circle_filled(r.center(), 10.0, t.accent);
                } else if resp.hovered() {
                    ui.painter().circle_filled(r.center(), 10.0, t.hover);
                }
                let c = if d == now {
                    t.on_accent
                } else if dm != m {
                    t.faint
                } else {
                    t.text
                };
                ui.painter().text(r.center(), Align2::CENTER_CENTER, dd.to_string(), theme::regular(12.0), c);
                if resp.clicked() {
                    let (yy, mm, ddd) = civil_from_days(d);
                    if open {
                        acts.push(Action::Run("view.module", json!({"name": "calendar"})));
                    }
                    acts.push(Action::Run("calendar.goto", json!({"date": format!("{yy:04}-{mm:02}-{ddd:02}")})));
                    st.mini_month = None;
                }
            }
        });
    }
}
