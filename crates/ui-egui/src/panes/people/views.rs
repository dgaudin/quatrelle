// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Everyone as business cards side by side, or in a table of the columns chosen (Outlook's
//! Business Card and List views), the List view arranged by a column, under headings when it's
//! one of Categories, Company or Location.

use super::*;

/// The phone a business card shows, as Outlook's Business Card view does: the business one
/// (work, voice, or the preferred number). Without one, Outlook leaves the line empty — no
/// fallback to the first number, even a home or fax one.
fn business_phone(phones: &[quatrelle_engine::model::vcard::Typed]) -> Option<&quatrelle_engine::model::vcard::Typed> {
    phones.iter().find(|x| matches!(x.kind.as_str(), "work" | "voice" | "pref"))
}

/// Everyone as business cards, side by side (Outlook's Business Card view): a click picks one,
/// a double-click edits it.
pub(super) fn cards(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let people = shown(s, st);
    crate::widgets::solid_scroll_bars(ui);
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("people-cards").show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin::same(18)).show(ui, |ui| {
            if people.is_empty() {
                ui.label(RichText::new(tl!("No contacts yet.")).color(t.faint));
                return;
            }
            let card_w = 280.0;
            let card_h = 132.0;
            let gap = 12.0;
            let cols = (((ui.available_width() + gap) / (card_w + gap)).floor() as usize).max(1);
            for row in people.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for p in row {
                        let c = &p.card;
                        let name = c.display();
                        let selected = st.person.as_deref() == Some(c.uid.as_str());
                        let (r, resp) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                        let fill = if selected {
                            t.accent_soft
                        } else if resp.hovered() {
                            t.hover_row
                        } else {
                            t.surface
                        };
                        ui.painter().rect(r, 8.0, fill, egui::Stroke::new(1.0, if selected { t.accent } else { t.border }), egui::StrokeKind::Inside);
                        // A band in the person's colour down the left, with their picture when
                        // there is one (their card's, or the one the directory keeps for their
                        // address), their initials when there isn't.
                        let band = egui::Rect::from_min_size(r.min, vec2(74.0, card_h));
                        let color = theme::avatar_color(&name, t.dark);
                        ui.painter().rect_filled(band.shrink(1.0), egui::CornerRadius { nw: 7, sw: 7, ne: 0, se: 0 }, color.gamma_multiply(0.18));
                        let email = c.emails.first().map(|e| e.value.trim()).unwrap_or_default();
                        if c.photo.is_none() && !s.person_photo_known(email) && s.photo_possible_for(email) && ui.clip_rect().intersects(r) {
                            acts.push(Action::Run("contact.photo", json!({ "email": email })));
                        }
                        let texture = picture(s, c).and_then(|p| photo_texture(ui, &c.uid, p));
                        match texture {
                            Some(tex) if tex.size_vec2().x > 0.0 && tex.size_vec2().y > 0.0 => {
                                // At the top of the band, its shape kept.
                                let side = band.width() - 8.0;
                                let cell = egui::Rect::from_min_size(band.min + vec2(4.0, 4.0), vec2(side, side));
                                let size = tex.size_vec2();
                                let scale = (side / size.x).min(side / size.y);
                                let rect = egui::Rect::from_center_size(cell.center(), size * scale);
                                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                                ui.painter().image(tex.id(), rect, uv, egui::Color32::WHITE);
                            }
                            _ => {
                                widgets::avatar(ui, band.center(), 24.0, &initials(&name), color);
                            }
                        }
                        let x = band.right() + 12.0;
                        let w = r.right() - x - 10.0;
                        let mut y = r.top() + 12.0;
                        let mut line = |text: &str, font: egui::FontId, color: egui::Color32| {
                            if text.is_empty() {
                                return;
                            }
                            let g = widgets::one_line(ui, text, font, color, w);
                            let h = g.size().y;
                            ui.painter().galley(egui::pos2(x, y), g, color);
                            y += h + 3.0;
                        };
                        line(&name, theme::bold(14.5), t.text);
                        line(&c.title, theme::regular(12.0), t.dim);
                        line(&c.org, theme::regular(12.0), t.dim);
                        for e in c.emails.iter().take(2) {
                            line(&e.value, theme::regular(12.0), t.accent);
                        }
                        if let Some(ph) = business_phone(&c.phones) {
                            line(&ph.value, theme::regular(12.0), t.text);
                        }
                        if resp.clicked() {
                            st.person = Some(c.uid.clone());
                        }
                        // Someone only read opens as their card in a window of its own, as Outlook's.
                        if resp.double_clicked() {
                            match s.person_read_only(&c.uid) {
                                true => acts.push(Action::PersonWindow { uid: c.uid.clone(), people: false }),
                                false => acts.push(Action::Dialog(Dialog::edit_contact(c))),
                            }
                        }
                        resp.context_menu(|ui| {
                            if let Some(e) = c.emails.first() {
                                favorite_menu(ui, s, &e.value, acts);
                            }
                        });
                    }
                });
                ui.add_space(gap);
            }
        });
    });
}

/// Everyone in a table (Outlook's List view): the name and the columns chosen (right-click the
/// header), sorted by the column clicked.
pub(super) fn phone_list(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let people = shown(s, st);
    let list = s.prefs.people_list.clone();
    let rows = arranged(s, &people, &list);
    egui::Frame::new().inner_margin(Margin::same(14)).show(ui, |ui| {
        let w = ui.available_width();
        // Column widths: the name a share and a half, the others by their weight.
        let cols: Vec<Option<Column>> = std::iter::once(None).chain(list.columns.iter().copied().map(Some)).collect();
        let weight = |c: &Option<Column>| c.map_or(1.5, Column::weight);
        let total: f32 = cols.iter().map(weight).sum::<f32>().max(1.0);
        let widths: Vec<f32> = cols.iter().map(|c| w * weight(c) / total).collect();
        let row = |ui: &mut Ui, cells: &[String], header: bool, fill: Option<egui::Color32>| -> (egui::Response, Vec<egui::Rect>) {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
            if let Some(f) = fill {
                ui.painter().rect_filled(r, 4.0, f);
            }
            let mut x = r.left() + 8.0;
            let mut rects = Vec::new();
            for (cw, text) in widths.iter().zip(cells) {
                let font = if header { theme::bold(12.5) } else { theme::regular(13.0) };
                let g = widgets::one_line(ui, text, font, if header { t.dim } else { t.text }, cw - 12.0);
                ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, t.text);
                rects.push(egui::Rect::from_min_size(egui::pos2(x - 8.0, r.top()), vec2(*cw, r.height())));
                x += cw;
            }
            (resp, rects)
        };
        // The header: click a column to sort by it (again: the other way); right-click to choose.
        let arrow = if list.descending { " ↓" } else { " ↑" };
        let heads: Vec<String> = cols
            .iter()
            .map(|c| {
                let name = c.map_or_else(|| tl!("Full name").to_string(), |c| tl!(c.label()).to_string());
                if *c == list.sort { format!("{name}{arrow}") } else { name }
            })
            .collect();
        let (head, rects) = row(ui, &heads, true, None);
        if head.clicked()
            && let Some(p) = head.interact_pointer_pos()
            && let Some(i) = rects.iter().position(|r| r.contains(p))
            && let Some(c) = cols.get(i)
        {
            let descending = *c == list.sort && !list.descending;
            acts.push(Action::Run("contacts.view", json!({"sort": c.map(Column::code), "descending": descending})));
        }
        head.on_hover_text(tl!("Click a column to sort by it; right-click to choose the columns")).context_menu(|ui| column_menu(ui, s, acts));
        let line = ui.available_rect_before_wrap();
        ui.painter().line_segment([line.left_top(), line.right_top()], egui::Stroke::new(1.0, t.border));
        ui.add_space(2.0);
        if people.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(tl!("No contacts yet.")).color(t.faint));
        }
        crate::widgets::solid_scroll_bars(ui);
        egui::ScrollArea::vertical().auto_shrink(false).id_salt("people-phone").show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, line) in rows.iter().enumerate() {
                let p = match line {
                    Row::Head(name, n) => {
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("{name} ({n})")).font(theme::bold(12.5)).color(t.accent));
                        ui.add_space(2.0);
                        continue;
                    }
                    Row::Person(p) => *p,
                };
                let c = &p.card;
                let cells: Vec<String> = cols
                    .iter()
                    .map(|col| {
                        col.map_or_else(
                            || c.display(),
                            |col| if matches!(col, Column::Birthday) { crate::i18n::date(&col.text(s, p)) } else { col.text(s, p) },
                        )
                    })
                    .collect();
                let selected = st.person.as_deref() == Some(c.uid.as_str());
                let id = ui.scope_id().with(("phone-row", i));
                let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
                let fill = if selected {
                    Some(t.accent_soft)
                } else if hovered {
                    Some(t.hover_row)
                } else if i % 2 == 1 {
                    Some(t.chrome)
                } else {
                    None
                };
                let resp = ui.push_id(id, |ui| row(ui, &cells, false, fill).0).inner;
                if resp.clicked() {
                    st.person = Some(c.uid.clone());
                }
                // Someone only read opens as their card in a window of its own, as Outlook's.
                if resp.double_clicked() {
                    match s.person_read_only(&c.uid) {
                        true => acts.push(Action::PersonWindow { uid: c.uid.clone(), people: false }),
                        false => acts.push(Action::Dialog(Dialog::edit_contact(c))),
                    }
                }
                resp.context_menu(|ui| {
                    if let Some(e) = c.emails.first() {
                        favorite_menu(ui, s, &e.value, acts);
                    }
                });
            }
        });
    });
}

/// A line of the List view: a heading (its name and how many are under it), or someone.
pub(crate) enum Row<'a> {
    Head(String, usize),
    Person(&'a quatrelle_engine::Person),
}

/// The List view's lines: everyone by name, or by the column sorted on (then by name); under
/// headings when it's Categories, Company or Location (someone with two categories under both,
/// those without any first); the other way round when `descending`.
pub(crate) fn arranged<'a>(s: &Session, people: &'a [quatrelle_engine::Person], list: &ListSettings) -> Vec<Row<'a>> {
    let name = |p: &quatrelle_engine::Person| p.card.display().to_lowercase();
    let Some(col) = list.sort else {
        let mut v: Vec<&quatrelle_engine::Person> = people.iter().collect();
        if list.descending {
            v.reverse();
        }
        return v.into_iter().map(Row::Person).collect();
    };
    if !col.heads() {
        let mut v: Vec<&quatrelle_engine::Person> = people.iter().collect();
        v.sort_by_cached_key(|p| (col.text(s, p).to_lowercase(), name(p)));
        if list.descending {
            v.reverse();
        }
        return v.into_iter().map(Row::Person).collect();
    }
    let mut groups: std::collections::BTreeMap<String, (String, Vec<&quatrelle_engine::Person>)> = std::collections::BTreeMap::new();
    for p in people {
        let keys: Vec<String> = match col {
            Column::Categories if !p.card.categories.is_empty() => p.card.categories.clone(),
            Column::Categories => vec![String::new()],
            _ => vec![col.text(s, p).trim().to_string()],
        };
        for k in keys {
            groups.entry(k.to_lowercase()).or_insert_with(|| (k.clone(), Vec::new())).1.push(p);
        }
    }
    let none = match col {
        Column::Categories => tl!("No category"),
        Column::Company => tl!("No company"),
        _ => tl!("No location"),
    };
    let mut out = Vec::new();
    let mut all: Vec<(String, Vec<&quatrelle_engine::Person>)> = groups.into_values().collect();
    if list.descending {
        all.reverse();
    }
    for (head, mut v) in all {
        v.sort_by_cached_key(|p| name(p));
        if list.descending {
            v.reverse();
        }
        out.push(Row::Head(if head.is_empty() { none.to_string() } else { head }, v.len()));
        out.extend(v.into_iter().map(Row::Person));
    }
    out
}
