// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What an open thread is given at its head: its bell (a click has every reply of it told, another
//! leaves it to its conversation again; the arrow beside it has the four levels), and ⋯, which renames
//! it for everyone (its author, or who moderates the conversation) and copies the link of its first
//! message. Under them, why the last of these changes wasn't made. Offered where the service has the
//! command; a change on its way is waited for before another.
//!
//! What is hostile here: the thread's title and its author's name are strangers', and drawn elsewhere;
//! whether it can be renamed is a hint for showing the entry, the server's answer decides; why it
//! refused is one of the sentences Quatrelle has (`panes/talk.rs`), never its own words.

use egui::{RichText, Ui};
use quatrelle_engine::model::pim::teams::{NotifyLevel, ThreadSummary};
use serde_json::json;

use crate::icons::Icon;
use crate::panes::conversations::{Pane, Service, more_button};
use crate::{Action, widgets};

/// A level as the thread's menu says it: by default, what its conversation does.
fn level_said(level: NotifyLevel) -> &'static str {
    if level == NotifyLevel::Default { tl!("Same as the conversation") } else { tl!(level.label()) }
}

/// The bell and ⋯ of `thread`, the open one, for a layout that goes from the end: ⋯ first.
pub(crate) fn thread_tools(p: &Pane, ui: &mut Ui, thread: &ThreadSummary, acts: &mut Vec<Action>) {
    let (s, t, service) = (p.session(), &p.t, p.view.service);
    let Some(chat) = p.view.open else { return };
    ui.spacing_mut().item_spacing.x = 4.0;
    // One change at a time, whichever the thread (the engine takes no other meanwhile), the link of its
    // first message, and whether it can be renamed: Talk alone says them.
    let (going, link, renames) = match service {
        Service::Talk => {
            let moderates = || s.talk_chats.room(chat).is_some_and(|r| r.moderates());
            let renames = !p.view.read_only && (thread.own || moderates());
            (s.talk_chats.threads.going.is_some(), s.talk_message_link(chat, &thread.root), renames)
        }
        Service::Teams | Service::Webex => (false, None, false),
    };
    if link.is_some() || renames {
        let more = more_button(ui, t);
        egui::Popup::menu(&more).show(|ui| {
            if renames && ui.add_enabled(!going, egui::Button::new((widgets::menu_icon(Some(Icon::Rename)), tl!("Rename the thread…")))).clicked() {
                acts.push(crate::panes::talk::threads::renaming::open(chat, thread));
                ui.close();
            }
            if let Some(link) = link
                && ui.button((widgets::menu_icon(Some(Icon::Link)), tl!("Copy the link"))).clicked()
            {
                ui.ctx().copy_text(link);
                ui.close();
            }
        });
    }
    let set = |level: NotifyLevel| service.act("notifyThread", json!({"chat": chat, "thread": thread.root, "level": level.code()}));
    if set(NotifyLevel::All).is_none() {
        return;
    }
    ui.add_enabled_ui(!going, |ui| {
        let levels = widgets::tiny_icon_button(ui, Icon::ChevronDown, "Thread notifications", t);
        egui::Popup::menu(&levels).show(|ui| {
            for level in NotifyLevel::ALL {
                let item = egui::Button::new((widgets::menu_icon(None), level_said(level))).selected(level == thread.level);
                if ui.add(item).clicked() {
                    acts.extend(set(level));
                    ui.close();
                }
            }
        });
        // Every reply is told of, or not: the levels between are the arrow's.
        let all = thread.level == NotifyLevel::All;
        let icon = if thread.level == NotifyLevel::Never { Icon::ReminderOff } else { Icon::Reminder };
        let bell = widgets::bar_icon_button(ui, icon, "Follow this thread", t);
        if all {
            ui.painter().rect(bell.rect, 4.0, t.accent_soft, egui::Stroke::new(1.0, t.accent.gamma_multiply(0.5)), egui::StrokeKind::Inside);
            crate::icons::paint(ui.painter(), crate::icons::centered(bell.rect, 16.0), icon, t.accent);
        }
        widgets::named(ui, &bell, tl!("Follow this thread"), true, Some(all));
        if bell.on_hover_text(tf!("Notifications: {level}", level = level_said(thread.level))).clicked() {
            acts.extend(set(if all { NotifyLevel::Default } else { NotifyLevel::All }));
        }
    });
}

/// Why the last change asked of `thread` wasn't made, under its head, until another is asked.
pub(crate) fn thread_refused(p: &Pane, ui: &mut Ui, thread: &ThreadSummary) {
    let refused = match p.view.service {
        Service::Talk => p.session().talk_chats.threads.refused.as_ref(),
        Service::Teams | Service::Webex => None,
    };
    let Some((row, root, why)) = refused else { return };
    if p.view.open == Some(row.as_str()) && root.to_string() == thread.root {
        ui.add(egui::Label::new(RichText::new(crate::panes::talk::why_text(why)).size(12.5).color(p.t.danger)).wrap());
    }
}
