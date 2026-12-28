// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's header in the reading pane (or its window), which stays put while the message
//! scrolls under it, as Outlook's does: the subject and categories, who it's from and to and
//! when, what's to know about it (follow-up, importance, a doubtful sender, its signature or
//! encryption), and under it what can be done with it (Reply… or, in the Outbox, Send now…).

use super::*;
use quatrelle_engine::model::Summary;

mod about;
pub(super) mod tracking;

/// The narrowest the sender's column gets with the reply group beside it (narrower, the group
/// goes under the header).
const MIN_SENDER: f32 = 220.0;

/// The message's header; whether Reply | Reply all | Forward went in it, at the sender's right
/// ([`actions`] leaves them out then).
#[allow(clippy::too_many_arguments)]
pub(super) fn header(
    s: &mut Session,
    t: Tokens,
    ui: &mut Ui,
    r: &quatrelle_engine::Reading,
    p: &mime::Parsed,
    summary: &Option<Summary>,
    formatted: bool,
    in_window: bool,
    acts: &mut Vec<Action>,
) -> bool {
    let mut placed = false;
    subject_line(s, &t, ui, r, p, summary, in_window, acts);
    if let Some(m) = &summary {
        let cats = s.categories_of(m);
        if !cats.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for c in cats {
                    let color = theme::category_color(c.color, t.dark);
                    egui::Frame::new().fill(color.gamma_multiply(0.18)).corner_radius(10).inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
                        ui.label(RichText::new(crate::i18n::category(&c.name)).color(color).small());
                    });
                }
            });
        }
    }
    ui.add_space(10.0);

    // Sender card.
    ui.horizontal_top(|ui| {
        let (ar, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        // Outlook shows the sender's picture there: the one the directory keeps for
        // their address, asked for once (a server that keeps none is remembered).
        if !s.person_photo_known(&p.from.email) && s.photo_possible_for(&p.from.email) {
            acts.push(Action::Run("contact.photo", json!({ "email": p.from.email.trim() })));
        }
        match crate::people::address_picture(ui, s, &p.from.email, 44.0) {
            Some(photo) => photo.round(ui, ar.center(), 22.0),
            None => widgets::avatar(ui, ar.center(), 21.0, &p.from.initials(), theme::avatar_color(&p.from.email, t.dark)),
        }
        ui.add_space(4.0);
        // The date to the right, with room kept for it (the address ran under it in a
        // narrow pane); under the sender when the pane is too narrow for both.
        let when = summary.as_ref().map_or(p.date, |m| if p.date > 0 { p.date } else { m.date });
        let date = egui::WidgetText::from(RichText::new(crate::i18n::date(&dates::full_time(when, &s.clock))).color(t.dim).small()).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Small,
        );
        // In a pane wide enough, the reply group goes above the date, as Outlook's header has it.
        let full = offers_actions(s, r).then(|| action_width(ui, s, false));
        let with_actions = full.filter(|w| ui.available_width() - w - 16.0 >= MIN_SENDER);
        placed = with_actions.is_some();
        let right = with_actions.map_or(date.size().x, |w| w.max(date.size().x));
        let rest = ui.available_width() - right - 16.0;
        let beside = rest >= 200.0;
        let room = if beside { rest } else { ui.available_width() };
        ui.allocate_ui_with_layout(vec2(room, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_max_width(room);
            ui.horizontal_wrapped(|ui| {
                let shown = crate::bidi::shown(p.from.display()).0;
                let name = person_link(ui, &t, RichText::new(shown).font(theme::bold(15.0)).color(t.text));
                person_menus(s, &t, &name, &p.from, acts);
                if !p.from.name.is_empty() {
                    ui.label(RichText::new(format!("<{}>", p.from.email)).color(t.dim));
                }
                // From outside the organisation (with the tag on; never the user's own mail).
                if s.is_external(&p.from.email) {
                    let _ = external_tag(ui, &t);
                }
                let known = known_contact(ui.ctx(), s, &p.from.email).is_some();
                if !known && !p.from.email.is_empty() && widgets::tiny_icon_button(ui, Icon::Person, "Add to contacts", &t).clicked() {
                    acts.push(Action::Dialog(crate::Dialog::contact_from(&p.from)));
                }
            });
            // Long To/Cc fold to what fits on one line, with "+N more" to unfold (upstream #430).
            let lists = [("To:", &p.to), ("Cc:", &p.cc)];
            let unfolded_id = egui::Id::unique("people-unfolded").with((in_window, r.key.to_id()));
            let unfolded = ui.data(|d| d.get_temp::<bool>(unfolded_id)).unwrap_or(false);
            let width = ui.available_width();
            let folded: Vec<usize> = lists.iter().map(|(label, list)| people_fitting(ui, s, label, list, width)).collect();
            let folds = lists.iter().zip(&folded).any(|((_, list), n)| *n < list.len());
            let last = lists.iter().rposition(|(_, list)| !list.is_empty());
            for (k, ((label, list), fits)) in lists.iter().zip(&folded).enumerate() {
                if list.is_empty() {
                    continue;
                }
                let shown = if unfolded { list.len().min(MAX_PEOPLE_SHOWN) } else { *fits };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(RichText::new(format!("{} ", tl!(label))).color(t.dim).small());
                    for (i, a) in list.iter().take(shown).enumerate() {
                        if i > 0 {
                            ui.label(RichText::new("; ").color(t.dim).small());
                        }
                        // The name, its address on hover, as Outlook's.
                        let name = shown_name(ui.ctx(), s, a);
                        let r = person_link(ui, &t, RichText::new(crate::bidi::shown(&name).0).color(t.dim).small());
                        let r = if name != a.email.trim() && !a.email.trim().is_empty() { r.on_hover_text(a.email.trim()) } else { r };
                        person_menus(s, &t, &r, a, acts);
                    }
                    if !unfolded && shown < list.len() {
                        let more = format!("+{}", tf!("{n} more", n = list.len() - shown));
                        if fold_link(ui, &t, more).on_hover_text(tl!("Show all")).clicked() {
                            ui.data_mut(|d| d.insert_temp(unfolded_id, true));
                        }
                    } else if list.len() > MAX_PEOPLE_SHOWN {
                        let more = list.len() - MAX_PEOPLE_SHOWN;
                        ui.label(RichText::new(tf!(" and {n} more", n = more)).color(t.dim).small()).on_hover_text(addr::format_list(list));
                    }
                    if unfolded && folds && last == Some(k) {
                        ui.add_space(8.0);
                        if fold_link(ui, &t, tl!("Show fewer").to_string()).clicked() {
                            ui.data_mut(|d| d.insert_temp(unfolded_id, false));
                        }
                    }
                });
            }
            if !beside {
                ui.label(date.clone());
            }
        });
        if beside {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.allocate_ui_with_layout(vec2(right, 0.0), egui::Layout::top_down(egui::Align::Max), |ui| {
                    if let Some(w) = with_actions {
                        ui.allocate_ui_with_layout(vec2(w, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            action_row(s, &t, ui, r, p, formatted, false, in_window, acts);
                        });
                        ui.add_space(6.0);
                    }
                    ui.label(date);
                });
            });
        }
    });
    ui.add_space(8.0);
    // What Outlook says above a message: that it was replied to or forwarded (and when), its
    // follow-up date (or the day it was done), its importance.
    let due = summary.as_ref().and_then(|m| s.follow_up_due(m));
    let flagged = summary.as_ref().is_some_and(|m| m.flags.flagged);
    let complete = summary.as_ref().is_some_and(|m| m.flags.follow_up_complete());
    let importance = summary.as_ref().map_or(0, |m| m.importance);
    let acted = summary.as_ref().and_then(|m| acted_line(s, &m.flags));
    let policy = {
        use quatrelle_engine::model::PolicyKind;
        let (archive, retention) = (s.message_policy(&r.key, PolicyKind::Archive), s.message_policy(&r.key, PolicyKind::Retention));
        crate::panes::policy::policy_line(s, &r.key.account, archive.as_ref(), retention.as_ref())
    };
    if flagged || complete || importance != 0 || acted.is_some() || policy.is_some() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some((icon, text)) = acted {
                let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                icons::paint(ui.painter(), ir, icon, t.dim);
                ui.label(RichText::new(text).color(t.dim).small());
                ui.add_space(10.0);
            }
            if complete {
                let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                icons::paint(ui.painter(), ir, Icon::Done, t.dim);
                let text = match summary.as_ref().and_then(|m| s.follow_up_done(m)) {
                    Some(d) => tf!("Completed on {date}.", date = crate::i18n::date(&dates::day_label(d))),
                    None => tl!("Completed.").to_string(),
                };
                ui.label(RichText::new(text).color(t.dim).small());
                ui.add_space(10.0);
            }
            if flagged {
                let today = dates::today(&s.clock);
                let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                icons::paint(ui.painter(), ir, Icon::Flag, t.flag);
                let text = match due {
                    Some(d) if d < today => tf!("Follow up. Overdue: it was due {date}.", date = crate::i18n::date(&dates::day_label(d))),
                    Some(d) if d == today => tl!("Follow up. Due today.").to_string(),
                    Some(d) => tf!("Follow up. Due {date}.", date = crate::i18n::date(&dates::day_label(d))),
                    None => tl!("Follow up.").to_string(),
                };
                let overdue = due.is_some_and(|d| d < today);
                ui.label(RichText::new(text).color(if overdue { t.danger } else { t.dim }).small());
                ui.add_space(10.0);
            }
            if let Some(line) = &policy {
                ui.label(RichText::new(line).color(t.dim).small());
                ui.add_space(10.0);
            }
            if importance > 0 {
                ui.label(RichText::new(tl!("This message was sent with high importance.")).color(t.danger).small());
            } else if importance < 0 {
                ui.label(RichText::new(tl!("This message was sent with low importance.")).color(t.dim).small());
            }
        });
        ui.add_space(6.0);
    }
    about::about(s, &t, ui, &r.key, p, acts);
    if let Some(w) = &r.warning {
        sender_warning(&t, ui, w);
    }
    // The model's finding, below the sender check's banner (which has said the advice already).
    if let Some((score, reasons)) = s.scam_warning(&r.key, &p.message_id).map(|(sc, rs)| (sc, rs.to_vec()))
        && scam_banner(&t, ui, score, &reasons, r.warning.is_none())
    {
        acts.push(Action::Run("scam.notScam", json!({"key": r.key.to_id()})));
    }
    if let Some(sec) = &r.security {
        security::security_bar(s, &t, ui, r, sec);
    }
    placed
}

/// The line saying a message was replied to or forwarded, with its arrow: when, where the server
/// says (Exchange keeps the time of the last); both kept (IMAP), the reply (to all, or not), as the
/// list shows it.
/// Worded as the follow-up's "Completed on …", in Quatrelle's own words (clean room).
fn acted_line(s: &Session, f: &quatrelle_engine::model::Flags) -> Option<(Icon, String)> {
    let when = (f.acted > 0).then(|| crate::i18n::date(&dates::full_time(f.acted, &s.clock)));
    if f.replied_all() {
        Some((Icon::ReplyAll, when.map_or_else(|| tl!("Replied to all").to_string(), |date| tf!("Replied to all on {date}.", date = date))))
    } else if f.answered {
        Some((Icon::Reply, when.map_or_else(|| tl!("Replied").to_string(), |date| tf!("Replied on {date}.", date = date))))
    } else if f.forwarded {
        Some((Icon::Forward, when.map_or_else(|| tl!("Forwarded").to_string(), |date| tf!("Forwarded on {date}.", date = date))))
    } else {
        None
    }
}

/// Where the subject being changed is kept while it's typed: the message's, in the pane or its
/// window.
pub(crate) fn subject_edit_id(in_window: bool, key: &MessageKey) -> egui::Id {
    egui::Id::unique(("subject-edit", in_window, key.to_id()))
}

/// Whether message `key`'s subject box (in the pane or its window) holds the keyboard: it had it
/// when last drawn, or asks for it. Escape is the box's then, not the window's or the search's.
/// (egui gives up a box's keyboard to Escape before the pass that sees the key, so the box's
/// keeping its entry only while it has the keyboard is what tells: one drawn without it is put
/// away, [`subject_box`].)
pub(crate) fn subject_box_holds(ctx: &egui::Context, in_window: bool, key: &MessageKey) -> bool {
    ctx.data(|d| d.get_temp::<(String, bool)>(subject_edit_id(in_window, key)).is_some())
}

/// The subject made a box to type a new one in, the one it has in it, all of it selected.
fn start_subject_edit(ctx: &egui::Context, in_window: bool, key: &MessageKey, subject: &str) {
    ctx.data_mut(|d| d.insert_temp(subject_edit_id(in_window, key), (subject.to_string(), true)));
}

/// The subject (with a flag when flagged), and under it the message's categories. In a window of
/// its own, as Outlook's, a pencil beside it makes it a box to type a new one in (issue #392);
/// More actions has Edit subject, in the pane and the window alike.
#[allow(clippy::too_many_arguments)]
fn subject_line(
    s: &Session,
    t: &Tokens,
    ui: &mut Ui,
    r: &quatrelle_engine::Reading,
    p: &mime::Parsed,
    summary: &Option<Summary>,
    in_window: bool,
    acts: &mut Vec<Action>,
) {
    let editable = summary.as_ref().is_some_and(|m| s.subject_refused_for(&r.key, m).is_none());
    let editing = ui.data(|d| d.get_temp::<(String, bool)>(subject_edit_id(in_window, &r.key))).filter(|_| editable);
    if let Some((text, focus)) = editing {
        subject_box(ui, t, &r.key, &p.subject, in_window, text, focus, acts);
        return;
    }
    ui.horizontal_wrapped(|ui| {
        let subject = if p.subject.is_empty() { tl!("(no subject)") } else { p.subject.as_str() };
        crate::bidi::label(ui, subject, theme::bold(21.0), t.text);
        if summary.as_ref().is_some_and(|m| m.flags.flagged) {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), ir, Icon::Flag, t.flag);
        }
        if in_window && editable && widgets::tiny_icon_button(ui, Icon::Edit, "Edit subject", t).clicked() {
            start_subject_edit(ui.ctx(), in_window, &r.key, &p.subject);
        }
    });
}

/// The subject being changed: Enter or a click elsewhere keeps it (Undo puts the old one back),
/// Escape leaves it as it was.
#[allow(clippy::too_many_arguments)]
fn subject_box(ui: &mut Ui, t: &Tokens, key: &MessageKey, was: &str, in_window: bool, mut text: String, mut focus: bool, acts: &mut Vec<Action>) {
    let id = subject_edit_id(in_window, key);
    // Asked before the box sees the key: it gives up the focus to Escape too.
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    // Enter while an input method composes ends the composition: the box mustn't take it as
    // keeping the subject (egui's box gives up the keyboard to it whatever it's for).
    if crate::look::fields::input_method_composing(ui, id.with("box")) {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    }
    let resp = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(id.with("box"))
            .hint_text(tl!("Subject"))
            .font(theme::bold(21.0))
            .text_color(t.text)
            .char_limit(mime::SUBJECT_MAX)
            .desired_width(f32::INFINITY),
    );
    // What a screen reader says it's for (its hint isn't said).
    ui.ctx().accesskit_node_builder(resp.id, |n| n.set_label(tl!("Subject")));
    let pending = focus;
    crate::look::fields::focus_selecting_all(ui, &resp, &text, &mut focus);
    // Without the keyboard, none asked for, and not given up now (where a click elsewhere keeps
    // it): left behind, as the window went on to another message and back. Put away, as
    // Escape would, so it holds neither Escape nor the window's keys.
    let left_behind = !pending && !resp.lost_focus() && !ui.memory(|m| m.has_focus(resp.id));
    if left_behind || (escape && (resp.has_focus() || resp.lost_focus())) {
        ui.data_mut(|d| d.remove::<(String, bool)>(id));
    } else if resp.lost_focus() {
        ui.data_mut(|d| d.remove::<(String, bool)>(id));
        if text != was {
            acts.push(Action::Run("mail.editSubject", json!({"key": key.to_id(), "subject": text})));
        }
    } else {
        ui.data_mut(|d| d.insert_temp(id, (text, focus)));
    }
}

/// Whether the message has Reply | Reply all | Forward beside it, as Outlook's header has them in
/// the reading pane and in a message's own window: not in the Outbox (Send now… instead).
fn offers_actions(s: &Session, r: &quatrelle_engine::Reading) -> bool {
    s.outbox_entry(&r.key).is_none()
}

/// The reply group's labels.
const REPLY_GROUP: [(Icon, &str); 3] = [(Icon::Reply, "Reply"), (Icon::ReplyAll, "Reply all"), (Icon::Forward, "Forward")];

/// How wide [`action_row`] is, its icons alone when `compact`.
fn action_width(ui: &Ui, s: &Session, compact: bool) -> f32 {
    let snooze = if s.selection.is_empty() {
        0.0
    } else {
        ui.painter().layout_no_wrap(tl!("Snooze").to_string(), theme::regular(13.0), egui::Color32::WHITE).size().x + 34.0 + 6.0
    };
    widgets::button_group_width(ui, &REPLY_GROUP.map(|(_, l)| l), compact) + assistant::width(ui, s, compact) + 6.0 + 34.0 + snooze
}

/// Reply | Reply all | Forward as one group, as Outlook's, then Assistant (with a language model
/// set) and ⋯ with the rest; their icons alone when `compact`.
#[allow(clippy::too_many_arguments)]
fn action_row(
    s: &Session,
    t: &Tokens,
    ui: &mut Ui,
    r: &quatrelle_engine::Reading,
    p: &mime::Parsed,
    formatted: bool,
    compact: bool,
    in_window: bool,
    acts: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.x = 6.0;
    match widgets::button_group(ui, &REPLY_GROUP, t, compact) {
        Some(0) => acts.push(Action::Run("mail.reply", json!({}))),
        Some(1) => acts.push(Action::Run("mail.replyAll", json!({}))),
        Some(_) => acts.push(Action::Run("mail.forward", json!({}))),
        None => {}
    }
    // Issue #274: Snooze beside the message, as the ribbon's (what's selected: the message open).
    if !s.selection.is_empty() {
        let snooze = widgets::pill_button(ui, Icon::Clock, "Snooze", t);
        egui::Popup::menu(&snooze).show(|ui| crate::organize::snooze_menu(ui, s, t, acts));
    }
    assistant::button(s, t, ui, compact, acts);
    // More, as Outlook's ⋯ beside Forward: printing and saving too.
    let more = widgets::more_pill(ui, "More actions", t);
    egui::Popup::menu(&more).show(|ui| {
        let item = |ui: &mut Ui, icon: Icon, label: &str| ui.button((widgets::menu_icon(Some(icon)), tl!(label))).clicked();
        if item(ui, Icon::Print, "Print") {
            acts.push(Action::Print);
            ui.close();
        }
        if item(ui, Icon::Print, "Quick print") {
            acts.push(Action::QuickPrint);
            ui.close();
        }
        if item(ui, Icon::File, "Save as PDF…") {
            acts.push(Action::ExportPdf);
            ui.close();
        }
        if item(ui, Icon::Inbox, "Save as email (.eml)…") {
            acts.push(Action::SaveMessage);
            ui.close();
        }
        // (The browser saves emails alone.)
        if !s.jmap_only && item(ui, Icon::Inbox, "Save as Outlook message (.msg)…") {
            acts.push(Action::SaveMessageAsMsg);
            ui.close();
        }
        ui.separator();
        if item(ui, Icon::Calendar, "Reply with meeting") {
            // Its text alone: someone it went to can have no address yet, and would be left out.
            acts.push(if r.text_first { Action::Refuse(still_coming(r)) } else { Action::Dialog(crate::Dialog::meeting_from(s, p)) });
            ui.close();
        }
        // The message made into an event or a task of the user's own: its subject and text go in,
        // and the task is due on the day its follow-up flag is, when it has one.
        if item(ui, Icon::Calendar, "Create event") {
            acts.push(Action::Dialog(crate::Dialog::event_from(s, p)));
            ui.close();
        }
        if item(ui, Icon::Tasks, "Create task") {
            let mut params = json!({ "subject": p.subject, "notes": p.text.chars().take(4000).collect::<String>() });
            if let Some(day) = s.summary(&r.key).and_then(|m| s.follow_up_due(m)) {
                params["due"] = json!(quatrelle_engine::model::dates::day_string(day));
            }
            // Linked to the message by its Message-ID, where the account keeps the link: the
            // task opens it again (Open the message).
            if let Some(m) = s.summary(&r.key).filter(|m| !m.message_id.is_empty()) {
                params["message"] = json!(m.message_id);
            }
            acts.push(Action::TaskFromMessage(params));
            ui.close();
        }
        if item(ui, Icon::Forward, "Forward as attachment") {
            acts.push(Action::Run("mail.forwardAsAttachment", json!({})));
            ui.close();
        }
        // The answers and receipts of a message sent from here, whatever it asked for.
        if s.is_sent_copy(&r.key) && item(ui, Icon::Vote, "Tracking") {
            acts.push(Action::Run("mail.tracking", json!({"key": r.key.to_id()})));
            ui.close();
        }
        // Sent again, or the start of a new one.
        let (icon, label, act) = crate::dialogs::again_item(s, &r.key);
        if item(ui, icon, label) {
            acts.push(act);
            ui.close();
        }
        // The subject made a box to type a new one in (issue #392).
        if s.summary(&r.key).is_some_and(|m| s.subject_refused_for(&r.key, m).is_none()) && item(ui, Icon::Edit, "Edit subject") {
            start_subject_edit(ui.ctx(), in_window, &r.key, &p.subject);
            ui.close();
        }
        if item(ui, Icon::Search, "Find in message") {
            acts.push(Action::FindInMessage);
            ui.close();
        }
        // Traduction, as Outlook's ⋯ has it: greyed out without a language model in Options, and
        // while an answer to a question is still waited for, as the Assistant menu's entries are.
        let llm = !s.prefs.llm_url.trim().is_empty() && s.assistant.as_ref().is_none_or(|a| a.answer.is_some());
        if ui
            .add_enabled(llm, egui::Button::new((widgets::menu_icon(Some(Icon::Language)), tl!("Translate the message"))))
            .on_hover_text(tl!("Ask the language model set in Options to translate this message"))
            .clicked()
        {
            acts.push(Action::Run("assistant.translate", json!({})));
            ui.close();
        }
        if item(ui, Icon::Info, "Message headers") {
            acts.push(Action::Run("message.headers", json!({})));
            ui.close();
        }
        // One message as plain text, or formatted again; all mail's setting stays.
        super::plain_text_item(ui, &r.key, p, formatted, acts);
        // View › View message source, where Outlook has it (issue #27); the eye is Bcc's icon.
        // "View" as a menu says it (in French « Afficher », not the ribbon tab's « Affichage »).
        let view = crate::i18n::tc("menu", "View");
        ui.menu_button((widgets::menu_icon(Some(Icon::Bcc)), view), |ui| {
            if ui.button((widgets::menu_icon(Some(Icon::File)), tl!("View message source"))).clicked() {
                acts.push(Action::Run("message.source", json!({"key": r.key.to_id()})));
                ui.close();
            }
        });
    });
}

/// What can be done with the message (Reply… or, in the Outbox, Send now…): under the header
/// and outside its scrolling, so a long header never hides it (a reading pane at the bottom, too
/// short for the whole header, cut the buttons in half). Reply | Reply all | Forward come here
/// when the header had no room for them (`placed`: it had), their icons alone when even this
/// line is too narrow for their words.
#[allow(clippy::too_many_arguments)]
pub(super) fn actions(
    s: &mut Session,
    t: Tokens,
    ui: &mut Ui,
    r: &quatrelle_engine::Reading,
    p: &mime::Parsed,
    formatted: bool,
    in_window: bool,
    placed: bool,
    acts: &mut Vec<Action>,
) {
    if let Some((account, item)) = s.outbox_entry(&r.key) {
        // Microsoft won't take it over SMTP (issue #403): Microsoft Graph, which sends without it,
        // offered where the account can move there, asked first as the window asks.
        let graph = Session::outbox_trouble(&item).is_some_and(|(_, e)| e.starts_with(quatrelle_engine::model::MICROSOFT_SMTP_CLOSED))
            && s.can_use_graph(&account);
        egui::Frame::new().fill(t.warn.gamma_multiply(0.12)).corner_radius(6).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
            let why = match Session::outbox_trouble(&item) {
                // The server never said whether it took it: it may have gone, and Send now sends it
                // again once that's known.
                Some((true, e)) => tf!("It may have been sent: {error}", error = widgets::shorten(&crate::i18n::error(e), 140)),
                Some((false, e)) => tf!("Waiting in the Outbox. Last try: {error}", error = widgets::shorten(&crate::i18n::error(e), 140)),
                None if item.not_before > s.clock.now => {
                    tf!("Held in the Outbox: it will be sent {when}.", when = crate::i18n::date(&dates::full_time(item.not_before, &s.clock)))
                }
                None => tl!("Waiting in the Outbox: it will be sent when you're back online.").to_string(),
            };
            ui.label(RichText::new(why).color(t.text));
            if Session::outbox_trouble(&item).is_some_and(|(maybe_gone, _)| maybe_gone) {
                ui.label(
                    RichText::new(tl!("Before sending it again, ask who it was for, or look for it in Sent Items if your server keeps a copy there"))
                        .color(t.text),
                );
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if graph && widgets::pill_button(ui, Icon::Sync, "Use Microsoft Graph…", &t).clicked() {
                let email = s.account(&account).map(|a| a.config.email.clone()).unwrap_or_default();
                let error = quatrelle_engine::model::MICROSOFT_SMTP_CLOSED.to_string();
                acts.push(Action::Dialog(crate::dialogs::Dialog::MailboxClosed { account: account.clone(), email, error, sending: true }));
            }
            if widgets::pill_button(ui, Icon::Send, "Send now", &t).clicked() {
                acts.push(Action::Run("outbox.send", json!({"key": r.key.to_id()})));
            }
            if widgets::pill_button(ui, Icon::Drafts, "Edit", &t).clicked() {
                acts.push(Action::Run("outbox.edit", json!({"key": r.key.to_id()})));
            }
            if widgets::pill_button(ui, Icon::Delete, "Delete", &t).clicked() {
                delete(ui, &r.key, in_window, acts);
            }
        });
    } else if s.folder(&r.key.account, &r.key.folder).is_some_and(|f| f.role == quatrelle_engine::model::FolderRole::Drafts)
        || s.summary(&r.key).is_some_and(|m| m.flags.draft)
    {
        // A draft: carried on with, as it was saved.
        egui::Frame::new().fill(t.accent_soft).corner_radius(6).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tl!("Not sent yet: this is a draft.")).color(t.text));
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if widgets::pill_button(ui, Icon::Drafts, "Edit", &t).clicked() {
                acts.push(Action::Run("draft.edit", json!({"key": r.key.to_id()})));
            }
            if widgets::pill_button(ui, Icon::Delete, "Delete", &t).clicked() {
                delete(ui, &r.key, in_window, acts);
            }
        });
    } else if !placed {
        // On one line: their icons alone when it has no room for their words.
        let compact = ui.available_width() < action_width(ui, s, false);
        ui.horizontal(|ui| action_row(s, &t, ui, r, p, formatted, compact, in_window, acts));
    }
}

/// Delete pressed on the message read (with Shift, for good): asked first where it's for good, as
/// the Delete key does; in a window of its own, that window's message (not the list's
/// selection), as its toolbar does.
fn delete(ui: &Ui, key: &MessageKey, in_window: bool, acts: &mut Vec<Action>) {
    if in_window {
        acts.extend(crate::app::delete_from_window(key, crate::action::for_good(ui)));
    } else {
        acts.push(Action::delete_mail(ui));
    }
}

/// How many of `list` fit on one line `width` wide after `label`, with "+N more" after them when
/// that's not all (at least one: a name too long for the line wraps); all of them when they fit
/// (upstream #430). Measured as the header draws them: small, a "; " between.
fn people_fitting(ui: &Ui, s: &Session, label: &str, list: &[addr::EmailAddress], width: f32) -> usize {
    let small = egui::TextStyle::Small.resolve(ui.style());
    let w = |text: String| ui.painter().layout_no_wrap(text, small.clone(), Color32::WHITE).size().x;
    let sep = w("; ".into());
    let names: Vec<f32> = list.iter().take(MAX_PEOPLE_SHOWN).map(|a| w(crate::bidi::shown(&shown_name(ui.ctx(), s, a)).0.to_string())).collect();
    let start = w(format!("{label} "));
    let all = start + names.iter().sum::<f32>() + sep * names.len().saturating_sub(1) as f32;
    if names.len() == list.len() && all <= width {
        return list.len();
    }
    let more = |hidden: usize| w(format!("+{}", tf!("{n} more", n = hidden))) + 8.0;
    let mut used = start;
    let mut k = 0;
    for (i, nw) in names.iter().enumerate() {
        let add = nw + if i > 0 { sep } else { 0.0 };
        if used + add + more(list.len() - i - 1) > width {
            break;
        }
        used += add;
        k = i + 1;
    }
    k.max(1).min(list.len())
}

/// "+N more" or "Show fewer" by a message's To and Cc: a link's colour, small.
fn fold_link(ui: &mut Ui, t: &Tokens, text: String) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(t.accent).small()).frame(false))
}
