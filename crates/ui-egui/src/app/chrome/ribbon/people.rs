// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! People's ribbon: Home (a new contact, the one picked deleted, written to, invited, moved,
//! forwarded, categorized, flagged or marked private, how they're listed, someone found), Folder
//! (`people/folder.rs`: address books made, renamed, deleted, chosen and described) and View
//! (`people/view.rs`: the List view arranged by categories, company or location, the other way,
//! its columns; the layout and the windows).

use super::*;

mod folder;
mod view;
pub(super) use folder::folder;
pub(super) use view::view;

use crate::people::picking::about;

/// Home: New, Delete, Communicate, Current view, Actions, Share, Tags and Find.
pub(super) fn home(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let any = !s.accounts.is_empty();
    if widgets::big_accent(ui, Icon::Person, "New contact", &t, any).clicked() {
        acts.push(Action::Dialog(Dialog::new_contact()));
    }
    if widgets::big_button(ui, Icon::People, "New contact group", &t, any).clicked() {
        acts.push(crate::people::picking::new_group(s, st));
    }
    let r = widgets::big_more(ui, "New items", &t);
    egui::Popup::menu(&r).show(|ui| {
        ui.add_enabled_ui(any, |ui| {
            if ui.button(tl!("Contact")).clicked() {
                acts.push(Action::Dialog(Dialog::new_contact()));
                ui.close();
            }
            if ui.button(tl!("Contact group")).clicked() {
                acts.push(crate::people::picking::new_group(s, st));
                ui.close();
            }
            if ui.button(tl!("Email message")).clicked() {
                acts.push(Action::Run("mail.new", json!({})));
                // Written in the reading pane: Mail shows it.
                if !s.prefs.new_mail_window {
                    acts.push(Action::Run("view.module", json!({"name": "mail"})));
                }
                ui.close();
            }
            if ui.button(tl!("Meeting")).clicked() {
                acts.push(Action::Dialog(meeting_with(s, None)));
                ui.close();
            }
            if ui.button(tl!("Event")).clicked() {
                acts.push(Action::Dialog(Dialog::new_event(s, None)));
                ui.close();
            }
        });
    });
    groups.end(ui, &t, "New");
    let picked = st.person.as_deref().and_then(|u| s.person_ref(u));
    // Someone in a shared (read-only) address book can't be changed here.
    let changeable = picked.filter(|p| !s.person_read_only(&p.who()));
    // Too narrow a window draws the last groups compact, then folds them, from the right, as
    // Outlook's (New stays as it is).
    groups.fold(ui, &t, "Delete", Icon::Delete, |ui| {
        if widgets::big_button(ui, Icon::Delete, "Delete", &t, changeable.is_some()).clicked()
            && let Some(p) = changeable
        {
            acts.push(Action::Dialog(Dialog::ConfirmDeleteContact { uid: p.who(), name: p.card.display() }));
        }
    });
    groups.end(ui, &t, "Delete");
    groups.fold(ui, &t, "Communicate", Icon::People, |ui| {
        communicate(s, &t, ui, picked, acts);
    });
    groups.end(ui, &t, "Communicate");
    groups.fold(ui, &t, "Current view", Icon::Bcc, |ui| {
        // Outlook's Change View: the list with a card, business cards, a phone list.
        for v in crate::people::PeopleView::ALL {
            use crate::people::ViewIcon;
            if widgets::big_toggle(ui, v.icon(), v.label(), &t, s.prefs.people_view == v).clicked() && s.prefs.people_view != v {
                acts.push(Action::Run("contacts.view", json!({"view": v.code()})));
            }
        }
    });
    groups.end(ui, &t, "Current view");
    groups.fold(ui, &t, "Actions", Icon::Edit, |ui| {
        move_button(s, &t, ui, picked, acts);
        let refused = picked.and_then(|p| crate::people::change_refused(s, p));
        let editable = changeable.filter(|_| refused.is_none());
        let r = widgets::big_button(ui, Icon::Edit, "Edit", &t, editable.is_some());
        let r = match refused {
            Some(why) => r.on_disabled_hover_text(crate::i18n::sentence(tl!(why))),
            None => r,
        };
        if r.clicked()
            && let Some(p) = editable
        {
            acts.push(Action::Dialog(Dialog::edit_contact(&p.who(), p.card)));
        }
        if !cfg!(target_arch = "wasm32") {
            let r = widgets::big_button(ui, Icon::NewMail, "Mail merge", &t, any && !crate::people::shown(s, st).is_empty());
            if r.on_hover_text(tl!("A message of their own to each of the contacts picked, or to everyone shown when none are picked together"))
                .clicked()
            {
                acts.extend(crate::people::picking::mail_merge(s, st));
            }
        }
    });
    groups.end(ui, &t, "Actions");
    groups.fold(ui, &t, "Share", Icon::Forward, |ui| {
        let r = widgets::big_button(ui, Icon::Forward, "Forward contact", &t, picked.is_some());
        if r.on_hover_text(tl!("Their card as a file on a new message, to address and send")).clicked()
            && let Some(p) = picked
        {
            acts.push(Action::Run("contact.forward", about(&p.who(), json!({}))));
        }
        let (items, why) = permission_books(s);
        sharing::button(ui, &t, Icon::People, "Share contacts", &items, why, true, false, acts);
        widgets::small_stack(ui, |ui| open_shared_contacts(s, &t, ui, true, acts));
    });
    groups.end(ui, &t, "Share");
    groups.fold(ui, &t, "Tags", Icon::Tag, |ui| {
        tags(s, &t, ui, changeable, acts);
    });
    groups.end(ui, &t, "Tags");
    groups.fold(ui, &t, "Find", Icon::Search, |ui| {
        widgets::small_stack(ui, |ui| shared::find_people(s, st, ui, acts));
    });
    groups.last(ui, &t, "Find");
}

/// The account's own address books on a server that shares them, whose permissions can be read
/// now, and why none can when that's so.
fn permission_books(s: &Session) -> (Vec<sharing::Offered>, Option<&'static str>) {
    let all = crate::people::all_books(s);
    let accounts = all.iter().map(|(a, _, _)| a).collect::<std::collections::BTreeSet<_>>().len();
    let own = all.iter().filter(|(_, b, _)| quatrelle_engine::model::pim::shared_book_owner(&b.id).is_none());
    let candidates = own.map(|(a, b, email)| sharing::Offered {
        account: a.clone(),
        folder: quatrelle_engine::model::job::PermissionFolder::Contacts { id: b.id.clone() },
        name: crate::people::book_label(b, email, accounts),
    });
    sharing::offered(s, candidates.collect())
}

/// Open shared contacts: someone else's Contacts, read-only, from an Exchange account.
fn open_shared_contacts(s: &Session, t: &theme::Tokens, ui: &mut Ui, small: bool, acts: &mut Vec<Action>) {
    let can = s.accounts.iter().any(|a| a.config.ews.is_some() && a.config.graph.is_none() && !a.is_local());
    let r = if small {
        widgets::small_button(ui, Icon::SharedMailbox, "Open shared contacts", t, can)
    } else {
        widgets::big_button(ui, Icon::SharedMailbox, "Open shared contacts", t, can)
    };
    let r = if can { r } else { r.on_disabled_hover_text(tl!("Someone else's contacts open from an Exchange account")) };
    if r.clicked() {
        acts.push(Action::Dialog(Dialog::open_shared(crate::dialogs::OpenWhat::Contacts)));
    }
}

/// A new meeting, the person picked invited (`None`: no one yet).
fn meeting_with(s: &Session, who: Option<quatrelle_engine::PersonRef<'_>>) -> Dialog {
    let mut d = Dialog::new_event(s, None);
    if let Dialog::Event(f) = &mut d {
        f.inviting = true;
        let group = who.and_then(|p| s.kept_group(&p.who())).map(|g| quatrelle_engine::model::addr::group_ref(&g.who.item_id));
        let address = group.or_else(|| who.and_then(|p| p.card.emails.first()).map(|e| e.value.trim().to_string()));
        if let Some(address) = address {
            f.guests = quatrelle_engine::model::addr::format_field(&[quatrelle_engine::model::EmailAddress::new(
                who.map(|p| p.card.display()).unwrap_or_default(),
                address,
            )]);
        }
    }
    d
}

/// Communicate: a meeting with the person picked, and More (an email to them).
fn communicate(s: &Session, t: &theme::Tokens, ui: &mut Ui, picked: Option<quatrelle_engine::PersonRef<'_>>, acts: &mut Vec<Action>) {
    let email = picked.and_then(|p| match s.kept_group(&p.who()) {
        // A contact group is written to as itself.
        Some(g) => Some((p.card.display(), quatrelle_engine::model::addr::group_ref(&g.who.item_id))),
        None => p.card.emails.first().map(|e| (p.card.display(), e.value.clone())),
    });
    let any = !s.accounts.is_empty();
    let r = widgets::big_button(ui, Icon::People, "Meeting", t, any && email.is_some());
    if r.on_hover_text(tl!("A new meeting, them invited")).clicked() {
        acts.push(Action::Dialog(meeting_with(s, picked)));
    }
    let r = widgets::big_button(ui, Icon::ChevronDown, "More", t, email.is_some());
    egui::Popup::menu(&r).show(|ui| {
        if ui.button((widgets::menu_icon(Some(Icon::NewMail)), tl!("Email"))).clicked()
            && let Some((name, address)) = &email
        {
            acts.extend(crate::people::card::write_to(name, address));
            ui.close();
        }
    });
}

/// Move: the person picked to another address book, of this account or another (a menu of the
/// books that take contacts); greyed for someone in a shared book.
fn move_button(s: &Session, t: &theme::Tokens, ui: &mut Ui, picked: Option<quatrelle_engine::PersonRef<'_>>, acts: &mut Vec<Action>) {
    let all = crate::people::all_books(s);
    let accounts = all.iter().map(|(a, _, _)| a).collect::<std::collections::BTreeSet<_>>().len();
    let targets: Vec<&(String, quatrelle_engine::model::pim::BookInfo, String)> = match picked {
        Some(p) => all.iter().filter(|(a, b, _)| s.contact_move_refused(&p.who(), a, &b.id).is_none()).collect(),
        None => Vec::new(),
    };
    // A contact group is copied from here too.
    let copies = picked.map(|p| crate::people::picking::copy_targets(s, &p.who())).unwrap_or_default();
    let r = widgets::big_button(ui, Icon::Move, "Move", t, !targets.is_empty() || !copies.is_empty());
    let why = picked.and_then(|p| s.person_read_only(&p.who()).then(|| tl!("A contact in an address book shared with you stays there")));
    let r = match why {
        Some(why) => r.on_disabled_hover_text(why),
        None => r,
    };
    egui::Popup::menu(&r).show(|ui| {
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for (account, b, email) in &targets {
                if ui.button(crate::people::book_label(b, email, accounts)).clicked()
                    && let Some(p) = picked
                {
                    acts.push(Action::Run("contact.move", about(&p.who(), json!({"account": account, "book": b.id}))));
                    ui.close();
                }
            }
            if let Some(p) = picked.filter(|_| !copies.is_empty()) {
                if !targets.is_empty() {
                    ui.separator();
                }
                ui.menu_button(tl!("Copy to"), |ui| crate::people::picking::copy_items(ui, &p.who(), &copies, acts));
            }
        });
    });
}

/// Tags: Categorize, Follow up and Private for the person picked.
fn tags(s: &Session, t: &theme::Tokens, ui: &mut Ui, picked: Option<quatrelle_engine::PersonRef<'_>>, acts: &mut Vec<Action>) {
    let uid = picked.map(|p| p.who());
    let refused = uid.as_deref().and_then(|u| s.card_change_refused(u));
    let said = |r: egui::Response| match refused {
        Some(why) => r.on_disabled_hover_text(crate::i18n::sentence(tl!(why))),
        None => r,
    };
    let r = said(widgets::big_button(ui, Icon::Tag, "Categorize", t, picked.is_some() && refused.is_none()));
    egui::Popup::menu(&r).show(|ui| {
        let Some(p) = picked else { return };
        for c in &s.prefs.categories {
            let on = p.card.categories.iter().any(|x| x.eq_ignore_ascii_case(&c.name));
            let clicked = ui
                .horizontal(|ui| {
                    crate::organize::dot(ui, c.color, t.dark);
                    ui.selectable_label(on, crate::i18n::category(&c.name)).clicked()
                })
                .inner;
            if clicked {
                acts.push(Action::Run("contact.categorize", about(&p.who(), json!({"category": c.name, "on": !on}))));
                ui.close();
            }
        }
        // A category on the card the list doesn't have (put there elsewhere): it can go.
        for name in p.card.categories.iter().filter(|n| !s.prefs.categories.iter().any(|c| c.name.eq_ignore_ascii_case(n))) {
            if ui.selectable_label(true, name.as_str()).clicked() {
                acts.push(Action::Run("contact.categorize", about(&p.who(), json!({"category": name, "on": false}))));
                ui.close();
            }
        }
        ui.separator();
        if ui.button(tl!("New category…")).clicked() {
            acts.push(Action::Dialog(Dialog::NewCategory {
                name: String::new(),
                color: u8::try_from(s.prefs.categories.len() % 8).unwrap_or(0),
                error: None,
            }));
            ui.close();
        }
    });
    let flag = uid.as_deref().and_then(|u| s.contact_flag(u));
    let r = ui
        .add_enabled_ui(picked.is_some() && refused.is_none(), |ui| {
            widgets::big_toggle(ui, Icon::Flag, "Follow up", t, flag.as_ref().is_some_and(|f| !f.done))
        })
        .inner;
    let r = said(r);
    egui::Popup::menu(&r).show(|ui| {
        let Some(uid) = &uid else { return };
        for f in quatrelle_engine::model::dates::FollowUp::ALL {
            let label = crate::i18n::date(&quatrelle_engine::model::dates::day_label(f.due(&s.clock)));
            let clicked = ui
                .horizontal(|ui| {
                    let r = ui.selectable_label(false, tl!(f.label()));
                    ui.label(RichText::new(label).color(t.faint).small());
                    r.clicked()
                })
                .inner;
            if clicked {
                acts.push(Action::Run("contact.flag", about(uid, json!({"due": f.code()}))));
                ui.close();
            }
        }
        if ui.selectable_label(false, tl!("No date")).clicked() {
            acts.push(Action::Run("contact.flag", about(uid, json!({"due": "none"}))));
            ui.close();
        }
        ui.separator();
        let flagged = flag.as_ref().is_some_and(|f| !f.done);
        if ui.add_enabled(flagged, egui::Button::new(tl!("Mark complete"))).clicked() {
            acts.push(Action::Run("contact.flag", about(uid, json!({"complete": true}))));
            ui.close();
        }
        if ui.add_enabled(flag.is_some(), egui::Button::new(tl!("Clear flag"))).clicked() {
            acts.push(Action::Run("contact.flag", about(uid, json!({"on": false}))));
            ui.close();
        }
    });
    let private = picked.is_some_and(|p| p.card.private);
    let refused = uid.as_deref().and_then(|u| s.contact_private_refused(u));
    let r = ui.add_enabled_ui(picked.is_some() && refused.is_none(), |ui| widgets::big_toggle(ui, Icon::Lock, "Private", t, private)).inner;
    let r = match refused {
        Some(why) => r.on_disabled_hover_text(crate::i18n::sentence(tl!(why))),
        None => r.on_hover_text(tl!("Not shown to those you share the address book with")),
    };
    if r.clicked()
        && refused.is_none()
        && let Some(uid) = &uid
    {
        acts.push(Action::Run("contact.private", about(uid, json!({"on": !private}))));
    }
}
