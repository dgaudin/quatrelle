// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Mail's Home tab: new mail, deleting (Ignore and Clean up stacked beside Delete), moving (and
//! the rules), answering (Meeting and More stacked beside Forward), Quick Steps, tags (and
//! Exchange's policies), and finding (a contact, the address book, a filter, a translation). Too
//! narrow a window draws the last groups compact, then folds them, from the right, as Outlook's.

use super::*;

/// Home: new mail, deleting, moving, answering, Quick Steps, tags and finding.
pub(crate) fn home(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let enabled = |id: &str| can_run(s, id);
    if widgets::big_accent(ui, Icon::NewMail, "New mail", &t, enabled("mail.new")).on_hover_text(tl!("New mail (Ctrl+N)")).clicked() {
        acts.push(Action::Run("mail.new", json!({})));
    }
    // New items of other kinds, as Outlook's New Email drop-down.
    let r = widgets::big_more(ui, "New items", &t);
    egui::Popup::menu(&r).show(|ui| {
        if ui.button(tl!("Email message")).clicked() {
            acts.push(Action::Run("mail.new", json!({})));
            ui.close();
        }
        if ui.button(tl!("Event")).clicked() {
            acts.push(Action::Dialog(Dialog::new_event(s, None)));
            ui.close();
        }
        if ui.button(tl!("Contact")).clicked() {
            acts.push(Action::Dialog(Dialog::new_contact()));
            ui.close();
        }
    });
    groups.end(ui, &t, "New");
    groups.fold(ui, &t, "Delete", Icon::Delete, |ui| delete_group(s, &t, ui, acts));
    groups.end(ui, &t, "Delete");
    groups.fold(ui, &t, "Move", Icon::Move, |ui| move_group(s, &t, ui, acts));
    groups.end(ui, &t, "Move");
    groups.fold(ui, &t, "Respond", Icon::Reply, |ui| respond_group(s, &t, ui, acts));
    groups.end(ui, &t, "Respond");
    // Quick Steps: each done to the selection in one click (Ctrl+Shift+1…9).
    groups.fold(ui, &t, "Quick steps", Icon::Steps, |ui| {
        let r = widgets::big_button(ui, Icon::Steps, "Quick steps", &t, true);
        egui::Popup::menu(&r).show(|ui| quick_steps_menu(ui, s, acts));
    });
    groups.end(ui, &t, "Quick steps");
    groups.fold(ui, &t, "Tags", Icon::Tag, |ui| tags_group(s, &t, ui, acts));
    groups.end(ui, &t, "Tags");
    // Find: a contact, the address book, a filter on the list, stacked as Outlook's; a
    // translation.
    groups.fold(ui, &t, "Find", Icon::Search, |ui| {
        widgets::small_stack(ui, |ui| {
            shared::find_people(s, st, ui, acts);
            // Show only some mail, as Outlook's Filter Email.
            let r = widgets::small_button(ui, Icon::Funnel, "Filter", &t, true);
            egui::Popup::menu(&r).show(|ui| {
                for f in quatrelle_engine::ListFilter::EVERY {
                    if ui.selectable_label(s.filter == f, tl!(f.label())).clicked() {
                        acts.push(Action::Run("list.filter", json!({"value": f.code()})));
                        ui.close();
                    }
                }
            });
        });
        // Traduction, as Outlook's Find group has it: greyed out without a
        // language model in Options (the command's own `when`).
        if widgets::big_button(ui, Icon::Language, "Translate", &t, enabled("assistant.translate"))
            .on_hover_text(tl!("Ask the language model set in Options to translate this message"))
            .on_disabled_hover_text(tl!("Ask the language model set in Options to translate this message"))
            .clicked()
        {
            acts.push(Action::Run("assistant.translate", json!({})));
        }
    });
    groups.last(ui, &t, "Find");
}

/// Move: Move to, Copy to, and Rules (one made from the sender of the message selected, or all of
/// them, as a message's own window offers them).
fn move_group(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if widgets::big_button(ui, Icon::Move, "Move to", t, can_run(s, "mail.move")).on_hover_text(tl!("Move to a folder (Ctrl+Shift+V)")).clicked() {
        acts.push(Action::Dialog(Dialog::move_to()));
    }
    if widgets::big_button(ui, Icon::Copy, "Copy to", t, can_run(s, "mail.copy")).on_hover_text(tl!("Copy to a folder (Ctrl+Shift+Y)")).clicked() {
        acts.push(Action::Dialog(Dialog::copy_to()));
    }
    let r = widgets::big_button(ui, Icon::MailRules, "Rules", t, true);
    egui::Popup::menu(&r).show(|ui| {
        if let Some(m) = s.first_selected()
            && ui.button((widgets::menu_icon(Some(Icon::MailRules)), tl!("Create rule…"))).clicked()
        {
            // A colleague's address may be Exchange's internal one, kept as a name alone: the
            // rule goes by the name then.
            let sender = if m.from.email.trim().is_empty() { m.from.name.trim() } else { m.from.email.trim() };
            let server = s.server_kind(&m.key.account).is_some();
            acts.push(Action::Dialog(Dialog::rule_from(sender, Some(&m.key.account), server, Some(&m.key.folder))));
            ui.close();
        }
        if ui.button(tl!("Manage rules")).clicked() {
            acts.push(Action::Dialog(Dialog::Rules));
            ui.close();
        }
    });
}

/// Respond: Reply, Reply all and Forward, large, and beside them, small and stacked as Outlook's,
/// Meeting — Reply with meeting, as a message's own window has it, for the one message
/// selected: its sender and those it went to invited, nothing sent until the meeting is — and
/// More (Forward as attachment).
fn respond_group(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let enabled = |id: &str| can_run(s, id);
    for (id, icon, label, tip) in [
        ("mail.reply", Icon::Reply, "Reply", "Reply (Ctrl+R)"),
        ("mail.replyAll", Icon::ReplyAll, "Reply all", "Reply all (Ctrl+Shift+R)"),
        ("mail.forward", Icon::Forward, "Forward", "Forward (Ctrl+F)"),
    ] {
        if widgets::big_button(ui, icon, label, t, enabled(id)).on_hover_text(tl!(tip)).clicked() {
            acts.push(Action::Run(id, json!({})));
        }
    }
    let one = s.first_selected().filter(|_| s.selection.len() == 1).map(|m| m.key.clone());
    widgets::small_stack(ui, |ui| {
        let r = widgets::small_button(ui, Icon::Calendar, "Meeting", t, one.is_some() && !s.accounts.is_empty());
        if r.on_hover_text(tl!("Reply with meeting")).clicked()
            && let Some(d) = one.as_ref().and_then(|k| shared::meeting_about(s, k))
        {
            acts.push(Action::Dialog(d));
        }
        if s.talk_can_chat() {
            let r = widgets::small_button(ui, Icon::Talk, "By Talk", t, can_run(s, "talk.replyByTalk"));
            if r.on_hover_text(tl!("Reply with a Talk conversation, its link above your message")).clicked() {
                acts.push(Action::Run("talk.replyByTalk", json!({"intro": crate::panes::talk::link_intro()})));
            }
        }
        let r = widgets::small_button(ui, Icon::ChevronDown, "More", t, true).on_hover_text(tl!("More ways to respond"));
        egui::Popup::menu(&r).show(|ui| {
            let item = egui::Button::new((widgets::menu_icon(Some(Icon::Forward)), tl!("Forward as attachment")));
            if ui.add_enabled(enabled("mail.forwardAsAttachment"), item).clicked() {
                acts.push(Action::Run("mail.forwardAsAttachment", json!({})));
                ui.close();
            }
            // The message open sent again, or the start of a new one.
            if let Some(key) = s.reading.as_ref().map(|r| &r.key) {
                let (icon, label, act) = crate::dialogs::again_item(s, key);
                let item = egui::Button::new((widgets::menu_icon(Some(icon)), tl!(label)));
                if ui.add_enabled(enabled("mail.forward"), item).clicked() {
                    acts.push(act);
                    ui.close();
                }
            }
        });
    });
}

/// Delete: Delete and its menu, Ignore and Clean up stacked beside it, Archive, Junk and its menu.
fn delete_group(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let enabled = |id: &str| can_run(s, id);
    if widgets::big_button(ui, Icon::Delete, "Delete", t, enabled("mail.delete")).on_hover_text(tl!("Delete (Del)")).clicked() {
        acts.push(Action::delete_mail(ui));
    }
    let ignoring = !s.selection.is_empty() && s.selected_iter().all(|m| s.is_ignored(m));
    // Ignore the conversation and clean up, as Outlook's Delete drop-down.
    let r = widgets::big_more(ui, "More delete options", t);
    egui::Popup::menu(&r).show(|ui| {
        let label = if ignoring { "Stop ignoring the conversation" } else { "Ignore the conversation" };
        if ui
            .add_enabled(enabled("mail.ignore"), egui::Button::new(tl!(label)))
            .on_hover_text(tl!("Its messages, and replies that arrive later, go to Deleted Items"))
            .clicked()
        {
            acts.push(Action::Run("mail.ignore", json!({})));
            ui.close();
        }
        ui.separator();
        clean_up_items(ui, s, acts);
    });
    // The same two, small and stacked, as Outlook's ribbon has them.
    widgets::small_stack(ui, |ui| {
        if widgets::small_button(ui, Icon::Ignore, if ignoring { "Stop ignoring" } else { "Ignore" }, t, enabled("mail.ignore"))
            .on_hover_text(tl!("Its messages, and replies that arrive later, go to Deleted Items"))
            .clicked()
        {
            acts.push(Action::Run("mail.ignore", json!({})));
        }
        let can = enabled("mail.cleanUp") || (enabled("folder.cleanUp") && !s.view_read_only());
        let r = widgets::small_button(ui, Icon::Delete, "Clean up", t, can);
        egui::Popup::menu(&r).show(|ui| clean_up_items(ui, s, acts));
    });
    if widgets::big_button(ui, Icon::Archive, "Archive", t, enabled("mail.archive")).on_hover_text(tl!("Archive (Backspace)")).clicked() {
        acts.push(Action::Run("mail.archive", json!({})));
    }
    let in_junk = s.view_role() == Some(FolderRole::Junk);
    let (jid, jl) = if in_junk { ("mail.notJunk", "Not junk") } else { ("mail.junk", "Report junk") };
    if widgets::big_button(ui, Icon::Junk, jl, t, enabled(jid)).clicked() {
        acts.push(Action::Run(jid, json!({})));
    }
    // The Junk drop-down: the sender's lists, as Outlook's.
    let r = widgets::big_more(ui, "Junk options", t);
    egui::Popup::menu(&r).show(|ui| junk_menu(ui, s, acts));
}

/// Clean Up: what a later reply quotes in full goes to Deleted Items, in the conversation
/// selected or in the whole folder.
fn clean_up_items(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    let tip = tl!("Messages quoted in full by a later reply go to Deleted Items");
    if ui.add_enabled(can_run(s, "mail.cleanUp"), egui::Button::new(tl!("Clean up conversation"))).on_hover_text(tip).clicked() {
        acts.push(Action::Run("mail.cleanUp", json!({})));
        ui.close();
    }
    if ui.add_enabled(can_run(s, "folder.cleanUp") && !s.view_read_only(), egui::Button::new(tl!("Clean up folder"))).on_hover_text(tip).clicked() {
        acts.push(Action::Run("folder.cleanUp", json!({})));
        ui.close();
    }
}

/// Tags: read or unread, the flag and its follow-up, categories, pinned, snoozed, and Exchange's
/// archive and retention policies for the mail selected.
fn tags_group(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let enabled = |id: &str| can_run(s, id);
    let first = s.first_selected();
    let first_unread = first.is_some_and(|m| !m.flags.seen);
    let (ricon, rlabel) = if first_unread { (Icon::Read, "Mark read") } else { (Icon::Unread, "Mark unread") };
    if widgets::big_button(ui, ricon, rlabel, t, enabled("mail.toggleRead")).on_hover_text("Read / Unread (Ctrl+Q / Ctrl+U)").clicked() {
        acts.push(Action::Run("mail.toggleRead", json!({})));
    }
    if widgets::big_button(ui, Icon::Flag, "Flag", t, enabled("mail.flag") && !s.selection.is_empty())
        .on_hover_text(tl!("Flag / Unflag (Insert)"))
        .clicked()
    {
        acts.push(Action::Run("mail.flag", json!({})));
    }
    // Follow Up: when it's due, as Outlook's flag drop-down.
    let r = widgets::big_more(ui, "Follow up", t);
    egui::Popup::menu(&r).show(|ui| organize::follow_up_menu(ui, s, t, acts, None));
    let sel = !s.selection.is_empty();
    let r = widgets::big_button(ui, Icon::Tag, "Categorize", t, sel);
    egui::Popup::menu(&r).show(|ui| organize::categorize_menu(ui, s, t, acts));
    let pinned = first.is_some_and(|m| m.flags.pinned());
    if widgets::big_button(ui, Icon::Pin, if pinned { "Unpin" } else { "Pin" }, t, sel).clicked() {
        acts.push(Action::Run("mail.pin", json!({"on": !pinned})));
    }
    let r = widgets::big_button(ui, Icon::Clock, "Snooze", t, sel);
    egui::Popup::menu(&r).show(|ui| organize::snooze_menu(ui, s, t, acts));
    // The policies Exchange offers for the mail selected, as its right-click menu has them;
    // there where an account offers some.
    if !s.offers_policies() {
        return;
    }
    let key = first.map(|m| m.key.clone()).filter(|k| s.offers_policy(&k.account, &k.folder));
    let r = widgets::big_button(ui, Icon::Clock, "Policy", t, key.is_some() && (enabled("mail.retentionPolicy") || enabled("mail.archivePolicy")));
    if let Some(k) = &key {
        egui::Popup::menu(&r).show(|ui| crate::panes::policy::policy_parts(ui, s, acts, crate::panes::policy::PolicyFor::Mail(k)));
    }
}
