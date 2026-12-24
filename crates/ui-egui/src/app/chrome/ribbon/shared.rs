// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What every module's ribbon shares: the Send / Receive tab, View's Layout and Window groups
//! (and the View tab made of them alone, where a module has nothing else to show there yet), the
//! Search tab's Close Search for the Calendar, People and Tasks, and Home's Search people and
//! Address book (Mail's and the Calendar's).

use super::*;

/// The most contacts Search people lists under its box.
const CONTACTS_LISTED: usize = 8;

/// Find › Search people and the Address book, as Outlook's Home tab has them: the caller stacks
/// them ([`widgets::small_stack`]).
pub(super) fn find_people(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    find_contact(s, st, ui, acts);
    if widgets::small_button(ui, Icon::AddressBook, "Address book", &t, true)
        .on_hover_text(tl!("Everyone you've written to or heard from, your contacts and your organisation's directory"))
        .clicked()
    {
        acts.push(Action::Dialog(Dialog::AddressBook(Box::new(crate::dialogs::AddressSearch::new()))));
    }
}

/// A meeting about a message, as Reply with Meeting makes one (Mail's Home, a message's window,
/// a flagged message in Tasks): its sender and those it went to invited, never the user's own
/// accounts; its subject; its text when it's the message being read and its text is here (else
/// none: it isn't read then). Nothing goes out until the meeting is sent from its own window.
pub(super) fn meeting_about(s: &Session, key: &quatrelle_engine::model::MessageKey) -> Option<Dialog> {
    if let Some(r) = s.reading.as_ref().filter(|r| &r.key == key && !r.text_first)
        && let Some(p) = &r.parsed
    {
        return Some(Dialog::meeting_from(s, p));
    }
    let m = s.message_by_id(&key.to_id())?;
    let p =
        quatrelle_engine::mime::Parsed { subject: m.subject.clone(), from: m.from.clone(), to: m.to.clone(), cc: m.cc.clone(), ..Default::default() };
    Some(Dialog::meeting_from(s, &p))
}

/// Send / Receive, the same in every module.
pub(super) fn send_receive(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let enabled = |id: &str| can_run(s, id);
    if widgets::big_button(ui, Icon::Sync, "Send / Receive all folders", &t, enabled("mail.sync")).on_hover_text("F9").clicked() {
        acts.push(Action::Run("mail.sync", json!({})));
    }
    // Outlook's Download All: every message on this computer, to read and
    // search it away from the server.
    if widgets::big_button(ui, Icon::Storage, "Download all", &t, enabled("account.downloadAll")).clicked() {
        acts.push(Action::Run("account.downloadAll", json!({})));
    }
    if widgets::big_button(ui, Icon::Folder, "Update folder", &t, enabled("folder.sync")).on_hover_text("Shift+F9").clicked() {
        acts.push(Action::Run("folder.sync", json!({})));
    }
    // Greyed: why, where its words were (a button egui knows to be off says only that).
    let r = widgets::big_button(ui, Icon::Send, "Send all", &t, enabled("outbox.send") && !s.prefs.work_offline)
        .on_hover_text(tl!("Send what's waiting in the Outbox"));
    let r = if s.prefs.work_offline {
        r.on_disabled_hover_text(tl!("Working offline"))
    } else {
        r.on_disabled_hover_text(tl!("Nothing is waiting in the Outbox"))
    };
    if r.clicked() {
        acts.push(Action::Run("outbox.send", json!({})));
    }
    groups.end(ui, &t, "Send & Receive");
    // Download: the work going on in each account, and Cancel all, which stops what stops with
    // nothing lost (never the changes waiting, the Outbox or a draft).
    if widgets::big_toggle(ui, Icon::Clock, "Show progress", &t, st.progress.is_some())
        .on_hover_text(tl!("The work going on in each account"))
        .clicked()
    {
        st.progress = if st.progress.is_some() { None } else { Some(crate::app::ProgressWindow::default()) };
    }
    let r = widgets::big_button(ui, Icon::Close, "Cancel all", &t, enabled("work.cancelAll"));
    let r = if enabled("work.cancelAll") {
        r.on_hover_text(tl!("Stop Download all, the search of the servers, imports and folder copies, keeping what's done"))
    } else {
        r.on_disabled_hover_text(tl!("Nothing going on can be stopped"))
    };
    if r.clicked() {
        if let Some(w) = st.progress.as_mut() {
            w.note_cancel(s);
        }
        acts.push(Action::Run("work.cancelAll", json!({})));
    }
    // Working offline: no connections; mail you send waits in the Outbox.
    if st.has_files {
        groups.end(ui, &t, "Download");
        let off = s.prefs.work_offline;
        if widgets::big_toggle(ui, Icon::Away, "Work offline", &t, off)
            .on_hover_text(tl!("Close every connection: changes, mail you send and drafts wait on this computer"))
            .clicked()
        {
            acts.push(Action::Run("mail.workOffline", json!({"on": !off})));
        }
        groups.last(ui, &t, "Preferences");
    } else {
        groups.last(ui, &t, "Download");
    }
}

/// View › Layout, in every module: the folder pane (each module's side pane) shown or not; in
/// Mail, where they act, the reading pane, the message list's look, Favorites, the To-Do bar and
/// the list's narrower spacing. The caller ends the group.
pub(super) fn layout(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let mail = s.module == Module::Mail;
    if mail {
        // Layout: where the reading pane is, and the folder pane shown or not.
        let r = widgets::big_button(ui, Icon::Layout, "Reading pane", &t, true);
        egui::Popup::menu(&r).show(|ui| {
            for (v, label) in [(ReadingPane::Right, "Right"), (ReadingPane::Bottom, "Bottom"), (ReadingPane::Off, "Off")] {
                if ui.radio(s.prefs.reading_pane == v, tl!(label)).clicked() {
                    acts.push(Action::Run("view.readingPane", json!({"value": label.to_lowercase()})));
                    ui.close();
                }
            }
        });
        // The list as cards or a table (Automatic: a table when the reading pane
        // is at the bottom or off, as Outlook switches).
        let r = widgets::big_button(ui, Icon::ListBullet, "Message list", &t, true);
        egui::Popup::menu(&r).show(|ui| {
            use quatrelle_engine::ListLayout as L;
            for (v, label, tip) in
                [(L::Auto, "Automatic", "A table when the reading pane is at the bottom or off"), (L::Cards, "Cards", ""), (L::Table, "Table", "")]
            {
                let r = ui.radio(s.prefs.list_layout == v, tl!(label));
                let r = if tip.is_empty() { r } else { r.on_hover_text(tl!(tip)) };
                if r.clicked() {
                    acts.push(Action::Run("view.listLayout", json!({"value": v.code()})));
                    ui.close();
                }
            }
        });
    }
    if widgets::big_toggle(ui, Icon::Folder, "Folder pane", &t, !s.prefs.folder_pane_minimized).clicked() {
        acts.push(Action::Run("view.folderPane", json!({})));
    }
    if mail {
        // Favorites at the top of the folder pane, hidden or shown (from upstream cb9f01c).
        if widgets::big_toggle(ui, Icon::Star, "Favorites", &t, s.prefs.show_favorites)
            .on_hover_text(tl!("Show Favorites at the top of the folder pane"))
            .clicked()
        {
            acts.push(Action::Run("view.favorites", json!({})));
        }
        // To-Do Bar: its parts, each ticked or not, or Off, as Outlook's menu.
        let r = widgets::big_button(ui, Icon::Tasks, "To-Do bar", &t, true);
        egui::Popup::menu(&r).show(|ui| {
            let bar = s.prefs.todo_bar();
            for (label, on, part) in [("Calendar", bar.calendar, "calendar"), ("People", bar.people, "people"), ("Tasks", bar.tasks, "tasks")] {
                let mut v = on;
                if ui.checkbox(&mut v, tl!(label)).changed() {
                    let p = match part {
                        "calendar" => json!({"calendar": v}),
                        "people" => json!({"people": v}),
                        _ => json!({"tasks": v}),
                    };
                    acts.push(Action::Run("view.todoBar", p));
                }
            }
            ui.separator();
            let mut off = !bar.any();
            if ui.checkbox(&mut off, tl!("Off")).changed() && off {
                acts.push(Action::Run("view.todoBar", json!({"calendar": false, "people": false, "tasks": false})));
            }
        });
        // Narrower spacing in the list, as Outlook's.
        widgets::small_stack(ui, |ui| {
            let mut v = s.prefs.compact;
            if widgets::ribbon_checkbox(ui, &mut v, tl!("Compact")).clicked() {
                acts.push(Action::Run("view.compact", json!({})));
            }
        });
    }
}

/// View › Window, in every module: the Reminders window shown again, the item selected opened in
/// a window of its own where it has one (a message, an appointment, a note), and every item's
/// window closed at once. The caller ends the group.
pub(super) fn window(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    // The reminders due, closed away: shown again (with none due, there's no window to show).
    let due = !st.reminders.due.is_empty();
    let r = widgets::big_button(ui, Icon::Reminder, "Reminders window", &t, due);
    let r = if due { r } else { r.on_disabled_hover_text(tl!("No reminder is due")) };
    if r.clicked() {
        st.reminders.closed.clear();
    }
    match s.module {
        Module::Mail => {
            let picked = s.focus.is_some() || !s.selection.is_empty() || s.reading.is_some();
            if widgets::big_button(ui, Icon::PopOut, "Open in new window", &t, picked).clicked() {
                acts.push(Action::Run("message.popOut", json!({})));
            }
        }
        Module::Calendar => {
            // The appointment selected in the grid, opened as a double click opens it.
            let picked = match &st.cal_pick {
                Some(crate::calendar::Pick::Item { uid, start, .. }) => Some((uid.clone(), *start)),
                _ => None,
            };
            if widgets::big_button(ui, Icon::PopOut, "Open in new window", &t, picked.is_some()).clicked()
                && let Some((uid, start)) = picked
                && let Some(pick) = st.cal_pick.clone()
            {
                let item = s.agenda(start, start.saturating_add(1)).into_iter().find(|i| i.uid == uid && pick.is(i));
                if let Some(d) = item.and_then(|i| Dialog::open_event_in(s, &crate::pim_dialogs::EventCopy::of(&i), &i.uid, i.occurrence)) {
                    acts.push(Action::Dialog(d));
                }
            }
        }
        Module::Notes => {
            let note = st.note_selected.as_deref().and_then(|u| s.note(u)).cloned();
            if widgets::big_button(ui, Icon::PopOut, "Open in new window", &t, note.is_some()).clicked()
                && let Some(n) = &note
            {
                crate::notes::open(st, n);
            }
        }
        // A contact, a task or a conversation has no window of its own yet.
        Module::People | Module::Tasks | Module::Conversations | Module::Talk | Module::Webex => {}
    }
    let embedded = ui.ctx().embed_viewports();
    if widgets::big_button(ui, Icon::Close, "Close all items", &t, items_open(s, embedded))
        .on_hover_text(tl!("Close the windows of messages, of their sources and of messages read apart; a message being written asks first"))
        .clicked()
    {
        let closing = close_all_items(s, embedded);
        // The message asked about comes to the front, its question in it.
        for a in &closing {
            if let Action::ForCompose(id, inner) = a
                && matches!(**inner, Action::Dialog(_))
            {
                ui.ctx().send_viewport_cmd_to(egui::ViewportId::from_hash_of(("compose-window", *id)), egui::ViewportCommand::Focus);
            }
        }
        acts.extend(closing);
    }
}

/// The View tab where a module has nothing of its own there yet: Layout and Window.
pub(super) fn view(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    layout(s, st, ui, acts);
    groups.end(ui, &t, "Layout");
    window(s, st, ui, acts);
    groups.last(ui, &t, "Window");
}

/// The Search tab of the Calendar, People and Tasks, while their box has words in it: Close
/// Search empties it, as Mail's does.
pub(super) fn close_search(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups) {
    let t = st.tokens;
    if widgets::big_button(ui, Icon::Close, "Close Search", &t, true).clicked() {
        match s.module {
            Module::Calendar => st.cal_search.query.clear(),
            Module::People => st.people_query.clear(),
            Module::Tasks => st.tasks.query.clear(),
            Module::Mail | Module::Notes | Module::Conversations | Module::Talk | Module::Webex => {}
        }
        st.tab = RibbonTab::Home;
    }
    groups.last(ui, &t, "Close");
}

/// A message being written in a window of its own (`embedded`: windows are drawn inside the
/// main one, the browser's, where a message is written in the reading pane instead), and not on
/// its way out.
fn in_its_window(c: &quatrelle_engine::Compose, embedded: bool) -> bool {
    c.window && !embedded && !c.sending
}

/// Whether Close all items has anything to close.
fn items_open(s: &Session, embedded: bool) -> bool {
    !s.windows.is_empty() || !s.sources.is_empty() || !s.loose.is_empty() || s.all_composes().any(|c| in_its_window(c, embedded))
}

/// What Close all items does: every message's window, every source's and every message read
/// apart closed; each message being written in a window of its own closed as its window's close
/// does: with nothing written in it, at once; written, the first one is asked about (Want to save
/// your changes?) in its window, and the others stay open, to close one at a time. None is ever
/// dropped without a word. Appointments' and notes' windows stay: what's typed in them isn't
/// asked about as they close.
pub(crate) fn close_all_items(s: &Session, embedded: bool) -> Vec<Action> {
    let mut out: Vec<Action> = Vec::new();
    out.extend(s.windows.iter().map(|w| Action::Run("message.closeWindow", json!({"key": w.key.to_id()}))));
    out.extend(s.sources.iter().map(|v| Action::Run("message.closeSource", json!({"key": v.key.to_id()}))));
    out.extend(s.loose.iter().map(|l| Action::Run("loose.close", json!({"key": l.key.to_id()}))));
    let windowed: Vec<&quatrelle_engine::Compose> = s.all_composes().filter(|c| in_its_window(c, embedded)).collect();
    let (written, blank): (Vec<_>, Vec<_>) = windowed.into_iter().partition(|c| s.written(c));
    out.extend(blank.iter().map(|c| Action::ForCompose(c.id, Box::new(Action::Run("compose.close", json!({"save": false}))))));
    // Asked last, so the message asked about is the one acted on once the others are closed.
    if let Some(c) = written.first() {
        out.push(Action::ForCompose(c.id, Box::new(Action::Dialog(Dialog::SaveChanges))));
    }
    out
}

/// How wide Search people's box is at least, as Outlook's.
const FIND_BOX_W: f32 = 150.0;

/// Search people's box's width: its hint whole in the interface's language, and never less than
/// [`FIND_BOX_W`]. Asked for by the box itself: the ribbon's stack starts its column at no width,
/// and egui gives a box no more than the room it finds (24 points there, its hint a "…").
fn find_box_width(ui: &Ui) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let hint = ui.painter().layout_no_wrap(tl!("Search people").to_string(), font, egui::Color32::WHITE).size().x;
    (hint + 16.0).max(FIND_BOX_W)
}

/// Search contacts, as Outlook's Find group has it: the contacts matching what's typed listed
/// under the box; one clicked (or the first, on Enter) opens their card in People.
fn find_contact(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let w = find_box_width(ui);
    let r = ui.add(egui::TextEdit::singleline(&mut st.contact_search).desired_width(w).min_size(egui::vec2(w, 0.0)).hint_text(tl!("Search people")));
    // Named for a screen reader, which read the hint alone as nothing.
    r.ctx.accesskit_node_builder(r.id, |n| n.set_label(tl!("Search people")));
    key_tips::field(ui, &r, tl!("Search people"));
    crate::app::people_box_drawn(ui, &r);
    let query = st.contact_search.trim().to_string();
    let found = if query.is_empty() { Vec::new() } else { contacts_found(ui.ctx(), s, &query) };
    let mut open = |uid: &str, st: &mut UiState| {
        acts.push(Action::OpenPerson { uid: uid.to_string(), cards: false });
        st.contact_search.clear();
    };
    if r.lost_focus()
        && ui.input(|i| i.key_pressed(egui::Key::Enter))
        && let Some((uid, ..)) = found.first()
    {
        open(uid, st);
        return;
    }
    let shown = if query.is_empty() {
        Some(egui::SetOpenCommand::Bool(false))
    } else if r.changed() || r.gained_focus() {
        Some(egui::SetOpenCommand::Bool(true))
    } else {
        None
    };
    let mut picked = None;
    egui::Popup::from_response(&r)
        .id(r.id.with("found"))
        .open_memory(shown)
        .kind(egui::PopupKind::Popup)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(220.0);
            if found.is_empty() {
                ui.label(RichText::new(tl!("No one matches.")).weak());
            }
            for (uid, name, email) in &found {
                let text = if email.is_empty() { name.clone() } else { format!("{name} <{email}>") };
                if ui.button((widgets::menu_icon(Some(Icon::Person)), text)).clicked() {
                    picked = Some(uid.clone());
                    ui.close();
                }
            }
        });
    if let Some(uid) = picked {
        open(&uid, st);
    }
}

/// The contacts matching `query` (their id, name and first address), the first few by name:
/// worked out once per search and per change to the address books, not at every frame (the
/// books can hold thousands).
fn contacts_found(ctx: &egui::Context, s: &Session, query: &str) -> Vec<(String, String, String)> {
    // One search kept, the last: what's typed next replaces it.
    let id = egui::Id::unique("contacts-found");
    if let Some((revision, kept, found)) = ctx.data(|d| d.get_temp::<(u64, String, Vec<(String, String, String)>)>(id))
        && revision == s.pim_revision
        && kept == query
    {
        return found;
    }
    let found: Vec<(String, String, String)> = s
        .people(query)
        .into_iter()
        .take(CONTACTS_LISTED)
        .map(|p| (p.card.uid.clone(), p.card.display(), p.card.emails.first().map(|e| e.value.trim().to_string()).unwrap_or_default()))
        .collect();
    ctx.data_mut(|d| d.insert_temp(id, (s.pim_revision, query.to_string(), found.clone())));
    found
}
