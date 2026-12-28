// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The card of the person picked: their picture, name, buttons and details.

use super::*;

/// The main pane: the person picked, or everyone as cards or a phone list.
pub fn show(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    match s.prefs.people_view {
        PeopleView::Cards => return cards(s, st, ui, acts),
        PeopleView::Phone => return phone_list(s, st, ui, acts),
        PeopleView::People => {}
    }
    let Some(p) = st.person.as_deref().and_then(|u| s.person_ref(u)) else {
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.35);
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::People, t.border);
                ui.add_space(8.0);
                ui.label(RichText::new(tl!("Pick someone to see their details")).color(t.faint));
            });
        });
        return;
    };
    person(s, &t, ui, p, acts);
}

/// Someone's card: their picture, name, buttons and details (in People, or in a window of its own).
pub(crate) fn person(s: &Session, t: &Tokens, ui: &mut Ui, p: quatrelle_engine::PersonRef<'_>, acts: &mut Vec<Action>) {
    let t = *t;
    let (c, who) = (p.card, p.who());
    let name = c.display();
    // A contact group: its members, and written to as itself.
    let group = s.kept_group(&who);
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin { left: 28, right: 28, top: 24, bottom: 24 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                // Outlook shows the picture an address book carries; without one, and for a
                // colleague, the one the directory keeps (asked for once).
                let photo = picture(s, p, true, acts);
                match photo.and_then(|p| portraits::person(ui, p, Cut::Whole, 72.0)) {
                    Some(photo) => photo.whole(ui, r),
                    None => {
                        let initials: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
                        widgets::avatar(ui, r.center(), 34.0, &initials, theme::avatar_color(&name, t.dark));
                    }
                }
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&name).font(theme::bold(22.0)).color(t.text));
                    let role = [c.title.as_str(), c.org.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                    if group.is_some() {
                        ui.label(RichText::new(tl!("Contact group")).color(t.dim));
                    }
                    if !role.is_empty() {
                        ui.label(RichText::new(role).color(t.dim));
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if let Some(e) = c.emails.first()
                            && widgets::pill_button(ui, Icon::NewMail, "Email", &t).clicked()
                        {
                            acts.extend(write_to(&name, &e.value));
                        }
                        // A contact group is written to as itself: its members when it goes.
                        if let Some(g) = &group
                            && widgets::pill_button(ui, Icon::NewMail, "Email", &t).clicked()
                        {
                            acts.extend(write_to(&name, &quatrelle_engine::model::addr::group_ref(&g.who.item_id)));
                        }
                        if let Some(e) = c.emails.first() {
                            let on = s.is_favorite_person(&e.value);
                            let label = if on { "Remove from Favorites" } else { "Add to Favorites" };
                            if widgets::pill_button(ui, Icon::Star, label, &t).clicked() {
                                acts.push(Action::Run("contact.favorite", json!({"email": e.value, "on": !on})));
                            }
                        }
                        if let Some(e) = c.emails.first() {
                            let who = quatrelle_engine::model::EmailAddress::new(name.clone(), e.value.clone());
                            crate::dialogs::colleague::button(ui, s, &t, None, &who, acts);
                        }
                        // Someone in a shared address book (an organisation's) is only read.
                        if s.person_read_only(&who) {
                            ui.label(RichText::new(tl!("In a shared address book: read-only")).color(t.faint).small());
                        } else {
                            // One that can't be changed here: Edit greyed, saying why, as the
                            // ribbon's.
                            let refused = super::change_refused(s, p);
                            let r = ui.add_enabled_ui(refused.is_none(), |ui| widgets::pill_button(ui, Icon::Drafts, "Edit", &t)).inner;
                            let r = match refused {
                                Some(why) => r.on_disabled_hover_text(crate::i18n::sentence(tl!(why))),
                                None => r,
                            };
                            if r.clicked() {
                                acts.push(Action::Dialog(Dialog::edit_contact(&who, c)));
                            }
                            if widgets::pill_button(ui, Icon::Delete, "Delete", &t).clicked() {
                                acts.push(Action::Dialog(Dialog::ConfirmDeleteContact { uid: who.clone(), name: c.display() }));
                            }
                        }
                    });
                });
            });
            marks(s, ui, &t, c, s.contact_flag(&who));
            if let Some(g) = &group {
                members(s, ui, &t, g, acts);
                if g.book == quatrelle_engine::GROUPS_BOOK {
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(super::kept_here()).color(t.faint).small()).wrap());
                }
            }
            ui.add_space(18.0);
            let field = |ui: &mut Ui, t: &Tokens, icon: Icon, value: &str, kind: &str| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    icons::paint(ui.painter(), r, icon, t.accent);
                    ui.label(RichText::new(value).color(t.text));
                    if !kind.is_empty() {
                        ui.label(RichText::new(kind).color(t.faint).small());
                    }
                });
            };
            for e in &c.emails {
                field(ui, &t, Icon::Unread, &e.value, &e.kind);
            }
            // Each number with what it is (Outlook's Business, Home, Mobile…).
            for ph in &c.phones {
                field(ui, &t, Icon::Phone, &ph.value, phone_kind(&ph.kind));
            }
            for a in c.addresses.iter().filter(|a| !a.is_empty()) {
                let kind = match a.kind.as_str() {
                    "work" => tl!("Business"),
                    "home" => crate::i18n::tc("kind", "Home"),
                    _ => tl!("Other"),
                };
                let lines =
                    [a.street.clone(), format!("{} {}", a.postcode.trim(), a.city.trim()).trim().to_string(), a.region.clone(), a.country.clone()]
                        .into_iter()
                        .filter(|x| !x.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join("\n");
                field(ui, &t, Icon::Location, &lines, kind);
            }
            if !c.birthday.is_empty() {
                field(ui, &t, Icon::Calendar, &crate::i18n::date(&quatrelle_engine::model::dates::birthday(&c.birthday)), tl!("Birthday"));
            }
            // Outlook's contact card: the work details an address book carries beside the name.
            if !c.department.is_empty() {
                field(ui, &t, Icon::Gear, &c.department, tl!("Department"));
            }
            if !c.office.is_empty() {
                field(ui, &t, Icon::Location, &c.office, tl!("Office"));
            }
            if !c.profession.is_empty() {
                field(ui, &t, Icon::Person, &c.profession, tl!("Profession"));
            }
            if !c.manager.is_empty() {
                field(ui, &t, Icon::Person, &c.manager, tl!("Manager"));
            }
            if !c.assistant.is_empty() {
                field(ui, &t, Icon::Person, &c.assistant, tl!("Assistant"));
            }
            for w in c.web_pages.iter().filter(|w| !w.value.is_empty()) {
                field(ui, &t, Icon::Info, &w.value, tl!("Web page"));
            }
            for im in c.ims.iter().filter(|im| !im.value.is_empty()) {
                field(ui, &t, Icon::Phone, &im.value, tl!("Instant messaging"));
            }
            if !c.nickname.is_empty() {
                field(ui, &t, Icon::Tag, &c.nickname, tl!("Nickname"));
            }
            if !c.spouse.is_empty() {
                field(ui, &t, Icon::Person, &c.spouse, tl!("Spouse"));
            }
            if !c.anniversary.is_empty() {
                field(ui, &t, Icon::Calendar, &c.anniversary, tl!("Anniversary"));
            }
            // The files kept with them (a `.pst` import's), as a message's attachments.
            let files = s.card_files(&who);
            if !files.is_empty() {
                ui.add_space(10.0);
                let of = crate::pim_dialogs::FilesOf::Contact { uid: who.clone() };
                crate::pim_dialogs::files::strip(ui, &t, &of, &files, acts);
            }
            if !c.note.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(tl!("Notes")).font(theme::bold(13.0)).color(t.dim));
                ui.label(RichText::new(&c.note).color(t.text));
            }
            ui.add_space(14.0);
            if let Some(a) = s.account(p.account) {
                ui.label(RichText::new(tf!("In the address book of {account}", account = a.config.email)).color(t.faint).small());
            }
        });
    });
}

/// A contact's marks under their name: its categories, each in its colour, private, and its
/// follow-up flag.
fn marks(s: &Session, ui: &mut Ui, t: &Tokens, c: &quatrelle_engine::model::vcard::Card, flag: Option<quatrelle_engine::model::vcard::ContactFlag>) {
    if c.categories.is_empty() && !c.private && flag.is_none() {
        return;
    }
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        for name in &c.categories {
            let color = s.prefs.categories.iter().find(|x| x.name.eq_ignore_ascii_case(name)).map_or(0, |x| x.color);
            crate::organize::dot(ui, color, t.dark);
            ui.label(RichText::new(tl!(name)).color(t.text).small());
            ui.add_space(6.0);
        }
        let mark = |ui: &mut Ui, icon: Icon, text: &str, color: egui::Color32| {
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            icons::paint(ui.painter(), r, icon, color);
            ui.label(RichText::new(text).color(color).small());
            ui.add_space(6.0);
        };
        if c.private {
            mark(ui, Icon::Lock, tl!("Private"), t.dim);
        }
        match &flag {
            Some(f) if f.done => mark(ui, Icon::Complete, tl!("Followed up"), t.dim),
            Some(f) if !f.due.is_empty() => {
                let day = crate::i18n::date(&quatrelle_engine::model::dates::birthday(&f.due));
                mark(ui, Icon::Flag, &tf!("Follow up by {date}", date = day), t.danger);
            }
            Some(_) => mark(ui, Icon::Flag, tl!("Flagged to follow up"), t.danger),
            None => {}
        }
    });
}

/// What a card's Email button does: a new message to the person, in Mail. The name is written
/// as a recipient's is (one with a comma quoted, as an Outlook "Last, First" name has): pasted
/// in bare, the comma parted it into two recipients, the first not an address.
/// A contact group's members, as its server gives them: asked once (as a message's field asks
/// to send to it), each by name and address.
fn members(s: &Session, ui: &mut Ui, t: &Tokens, g: &quatrelle_engine::KeptGroup, acts: &mut Vec<Action>) {
    ui.add_space(14.0);
    let x = match s.expansion_now(&g.account, &g.who) {
        Some(quatrelle_engine::Fetched::Ready(x)) => x,
        Some(quatrelle_engine::Fetched::Failed(e)) => {
            ui.label(RichText::new(tf!("This list couldn't be expanded: {error}", error = crate::i18n::error(e))).color(t.dim));
            return;
        }
        asked => {
            if asked.is_none() {
                acts.push(Action::Run(
                    "people.expand",
                    json!({"account": g.account, "itemId": g.who.item_id, "name": g.who.name, "kind": g.who.kind.code()}),
                ));
            }
            ui.add(egui::Spinner::new().size(14.0).color(t.faint));
            return;
        }
    };
    if x.members.is_empty() {
        ui.label(RichText::new(tl!("This list has no members")).color(t.dim));
        return;
    }
    ui.label(RichText::new(tf!("Members: {n}", n = crate::widgets::count_text(x.total as u64))).font(theme::bold(15.0)).color(t.text));
    ui.add_space(4.0);
    for m in &x.members {
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Person, t.accent);
            let shown = if m.name.trim().is_empty() { m.address.as_str() } else { m.name.as_str() };
            ui.label(RichText::new(shown).color(t.text));
            if !m.address.is_empty() && shown != m.address {
                ui.label(RichText::new(&m.address).color(t.faint).small());
            }
        });
    }
    let more = x.total.saturating_sub(x.members.len());
    if more > 0 {
        ui.label(RichText::new(tf!("and {n} more", n = crate::widgets::count_text(more as u64))).color(t.dim).small());
    }
}

pub(crate) fn write_to(name: &str, email: &str) -> [Action; 3] {
    let to = quatrelle_engine::model::EmailAddress::new(name, email).to_string();
    [Action::Run("mail.new", json!({})), Action::Run("compose.update", json!({ "to": to })), Action::Run("view.module", json!({"name": "mail"}))]
}

/// What a number is, as Outlook names it.
fn phone_kind(kind: &str) -> &'static str {
    match kind {
        "work" | "voice" => tl!("Business"),
        "home" => crate::i18n::tc("kind", "Home"),
        "cell" | "mobile" => tl!("Mobile"),
        "fax" => tl!("Fax"),
        "pager" => tl!("Pager"),
        _ => tl!("Other"),
    }
}
