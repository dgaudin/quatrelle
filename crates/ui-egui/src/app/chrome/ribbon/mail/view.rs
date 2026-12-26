// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Mail's View tab: Current view, Layout and Window, as every module's View has them, and Mail's
//! own groups:
//! its messages (conversations and their setting, Focused Inbox, plain text), their arrangement
//! (a gallery of every way to arrange them, the order reversed, the table's columns, the headings
//! collapsed or expanded, the preview line) and the theme. Too narrow a window draws the last
//! groups compact, then folds them, from the right, as Outlook's.

use quatrelle_engine::Arrange;

use super::*;

/// Each arrangement's icon in the gallery, in its order.
fn arrange_icon(a: Arrange) -> Icon {
    match a {
        Arrange::Date => Icon::Calendar,
        Arrange::From => Icon::Person,
        Arrange::To => Icon::Send,
        Arrange::Categories => Icon::Tag,
        Arrange::Flag => Icon::Flag,
        Arrange::Size => Icon::Storage,
        Arrange::Subject => Icon::Rename,
        Arrange::Type => Icon::File,
        Arrange::Attachments => Icon::Attach,
        Arrange::Account => Icon::Inbox,
        Arrange::Importance => Icon::Important,
        // Given by a column's heading alone, never in the gallery.
        Arrange::Sent | Arrange::Folder | Arrange::Cc | Arrange::Sensitivity | Arrange::Due | Arrange::Expires => Icon::ChevronDown,
    }
}

/// View: Current view, Layout and Window, as every module's View has them, and Mail's own
/// groups (its messages, their arrangement, the theme).
pub(crate) fn view(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    views::current_view(s, st, ui, quatrelle_engine::ViewModule::Mail, acts);
    groups.end(ui, &t, "Current view");
    // Too narrow a window draws the last groups compact, then folds them, from the right, as
    // Outlook's (Current view stays as it is).
    groups.fold(ui, &t, "Layout", Icon::Layout, |ui| shared::layout(s, st, ui, acts));
    groups.end(ui, &t, "Layout");
    groups.fold(ui, &t, "Messages", Icon::Conversations, |ui| messages_group(s, &t, ui, acts));
    groups.end(ui, &t, "Messages");
    groups.fold(ui, &t, "Arrangement", Icon::ListNumber, |ui| arrangement_group(s, &t, ui, acts));
    groups.end(ui, &t, "Arrangement");
    groups.fold(ui, &t, "Window", Icon::PopOut, |ui| shared::window(s, st, ui, acts));
    groups.end(ui, &t, "Window");
    groups.fold(ui, &t, "Theme", Icon::Sun, |ui| {
        widgets::small_stack(ui, |ui| {
            for (v, label) in [(None, "System"), (Some(false), "Light"), (Some(true), "Dark")] {
                if widgets::ribbon_radio(ui, st.dark == v, tl!(label)).clicked() {
                    acts.push(Action::SetDark(v));
                }
            }
        });
    });
    groups.last(ui, &t, "Theme");
}

/// Messages: small boxes stacked, as Outlook's: conversations and their setting, Focused Inbox;
/// plain text.
fn messages_group(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    widgets::small_stack(ui, |ui| {
        let mut v = s.prefs.conversations;
        if widgets::ribbon_checkbox(ui, &mut v, tl!("Conversations")).on_hover_text(tl!("Group messages by conversation")).clicked() {
            acts.push(Action::Run("view.conversations", json!({})));
        }
        let r = widgets::small_button(ui, Icon::Gear, "Conversation settings", t, true);
        egui::Popup::menu(&r).show(|ui| {
            let mut open = s.prefs.expand_conversation;
            if ui
                .checkbox(&mut open, tl!("Always list a conversation's messages"))
                .on_hover_text(tl!("Above the message read, the list of its conversation's messages stays unfolded"))
                .clicked()
            {
                acts.push(Action::Run("view.expandConversation", json!({"on": open})));
            }
            let mut others = s.prefs.conversation_folders;
            if ui
                .checkbox(&mut others, tl!("Include mail from other folders"))
                .on_hover_text(tl!("Your replies in Sent Items and messages filed in other folders, each with its folder's name"))
                .clicked()
            {
                acts.push(Action::Run("view.conversationFolders", json!({"on": others})));
            }
        });
        let mut v = s.prefs.focused_inbox;
        if widgets::ribbon_checkbox(ui, &mut v, tl!("Focused Inbox")).on_hover_text(tl!("Put newsletters and automatic mail in Other")).clicked() {
            acts.push(Action::Run("view.focused", json!({})));
        }
    });
    widgets::small_stack(ui, |ui| {
        // All mail without its formatting; one message's More actions (⋯)
        // switch that message alone.
        let mut plain = !s.prefs.show_html;
        if widgets::ribbon_checkbox(ui, &mut plain, tl!("Plain text")).on_hover_text(tl!("Show mail without its formatting")).clicked() {
            acts.push(Action::Run("view.html", json!({"on": !plain})));
        }
    });
}

/// Arrangement: the gallery of every way to arrange the list (the one in place lit), the order
/// reversed, the table's columns, its headings collapsed or expanded, and the preview line.
fn arrangement_group(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    for column in Arrange::ALL.chunks(3) {
        widgets::small_stack(ui, |ui| {
            for &a in column {
                if widgets::small_toggle(ui, arrange_icon(a), a.label(), t, s.arrange() == a)
                    .on_hover_text(tf!("Arrange by: {field}", field = tl!(a.label())))
                    .clicked()
                    && s.arrange() != a
                {
                    acts.push(Action::Run("view.arrange", json!({"by": a.code()})));
                }
            }
        });
    }
    widgets::small_stack(ui, |ui| {
        if widgets::small_toggle(ui, Icon::ChevronUp, "Reverse sort", t, s.reverse_sort()).clicked() {
            acts.push(Action::Run("view.reverseSort", json!({})));
        }
        // The table's columns, shown or left out (the list is a table at the bottom or off).
        let table = s.list_as_table();
        let r = widgets::small_button(ui, Icon::Plus, "Add columns", t, table);
        let r = if table { r } else { r.on_disabled_hover_text(tl!("The columns are those of the message list as a table")) };
        egui::Popup::menu(&r).show(|ui| crate::dialogs::mail_column_menu(ui, s, acts));
        let headings = s.rows().iter().any(|r| !matches!(r, quatrelle_engine::Row::Message { .. }));
        let r = widgets::small_button(ui, Icon::ChevronDown, "Expand/Collapse", t, headings);
        egui::Popup::menu(&r).show(|ui| expand_collapse_menu(ui, s, acts));
    });
    if widgets::big_toggle(ui, Icon::Read, "Message preview", t, s.prefs.show_preview)
        .on_hover_text(tl!("A line of each message's text under its subject"))
        .clicked()
    {
        acts.push(Action::Run("view.preview", json!({})));
    }
}

/// Expand/Collapse: the heading of the message selected, or every heading of the list.
fn expand_collapse_menu(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    let heading = s.focus.as_ref().or(s.selection.first()).and_then(|k| s.heading_of(k));
    let folded = heading.as_deref().is_some_and(|h| s.heading_collapsed(h));
    for (label, on) in [("Collapse the selected message's group", true), ("Expand the selected message's group", false)] {
        if ui.add_enabled(heading.is_some() && folded != on, egui::Button::new(tl!(label))).clicked()
            && let Some(h) = &heading
        {
            acts.push(Action::Run("list.collapse", json!({"heading": h, "collapsed": on})));
            ui.close();
        }
    }
    ui.separator();
    for (label, on) in [("Collapse every group", true), ("Expand every group", false)] {
        if ui.button(tl!(label)).clicked() {
            acts.push(Action::Run("list.collapse", json!({"collapsed": on})));
            ui.close();
        }
    }
}
