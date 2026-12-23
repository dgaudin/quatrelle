// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation's menu, for Talk and Teams alike: the right-click on a row of the list, and
//! Shift+F10 on the open one. It draws what `Session::chat_actions` lists as possible, with the
//! icon of each entry, a line between two groups, and acts on the row aimed at without opening
//! it (nothing is read, nothing is marked). An entry becomes a [`Pick`]; [`picked`] turns it into
//! the command to run, or into a question first ([`Ask`], `menus/asks.rs`): leaving, deleting and
//! clearing the history are asked, naming the conversation, renaming and describing take their
//! text in a small box. Copying a link only copies it.
//!
//! What is hostile here: the name of a conversation comes from a server (it is cut to one line
//! without hidden or direction characters before it is quoted), and what the server announces of
//! the rights is only a hint for showing an entry: the engine's list gives the entries, the
//! server's answer decides.

use egui::{Pos2, Response, Ui};
use quatrelle_engine::model::pim::teams::{ChatKind, NotifyLevel, one_line};
use quatrelle_engine::{ActionGroup, ChatAction, ChatActionId, ChatService, Session};
use serde_json::{Value, json};

use super::ConversationsUi;
use crate::icons::Icon;
use crate::{Action, widgets};

mod asks;
mod bell;
mod forward;
mod local;
mod message;
mod thread;

pub(crate) use asks::{Ask, draw_asks};
pub(crate) use bell::bell;
pub(crate) use forward::{PrivateDraft, begin_private_chat, each_frame};
#[cfg(test)]
pub(crate) use local::{HEADING, HOVER, NOTE, local_texts};
pub(crate) use local::{STAR, filter_label, first_local_note, label_of, local_section, mark, notifications_items as local_notifications_items};
pub(crate) use message::{answer, message_menu};
pub(crate) use thread::{thread_refused, thread_tools};

/// What the user picked in a conversation's menu: the service, the conversation (a row's id),
/// for a message's menu the message, the entry and the params it runs with.
#[derive(Clone, Debug)]
pub struct Pick {
    pub service: ChatService,
    pub chat: String,
    pub message: Option<String>,
    /// Where that message was drawn (`Reading::place`): what is done with it there, a quote, an edit, is
    /// done in the box of that place.
    pub place: String,
    pub id: ChatActionId,
    pub params: Value,
}

/// The icon of each entry (Fluent icons the window already has).
pub(crate) fn icon_of(id: ChatActionId) -> Icon {
    match id {
        ChatActionId::MarkRead => Icon::Read,
        ChatActionId::MarkUnread | ChatActionId::UnreadFrom => Icon::Unread,
        ChatActionId::Favorite | ChatActionId::Unfavorite => Icon::Star,
        ChatActionId::Notifications | ChatActionId::Remind | ChatActionId::Unremind => Icon::Reminder,
        ChatActionId::Calls | ChatActionId::Call => Icon::Phone,
        ChatActionId::Mute | ChatActionId::Unmute | ChatActionId::Hide | ChatActionId::Unhide => Icon::Ignore,
        ChatActionId::Archive | ChatActionId::Unarchive => Icon::Archive,
        ChatActionId::Rename => Icon::Rename,
        ChatActionId::Describe | ChatActionId::Edit => Icon::Edit,
        ChatActionId::People => Icon::People,
        ChatActionId::Settings => Icon::Gear,
        ChatActionId::Scheduled => Icon::DelayDelivery,
        ChatActionId::SharedItems => Icon::Image,
        ChatActionId::Threads => Icon::Threads,
        ChatActionId::CopyLink | ChatActionId::CopyMessageLink => Icon::Link,
        ChatActionId::MailLink | ChatActionId::NewChat => Icon::NewMail,
        ChatActionId::JoinCall => Icon::Video,
        ChatActionId::OpenInTeams => Icon::PopOut,
        ChatActionId::ClearHistory | ChatActionId::DeleteConversation | ChatActionId::Delete => Icon::Delete,
        ChatActionId::Leave => Icon::Close,
        ChatActionId::NewMeeting => Icon::Calendar,
        ChatActionId::Filter => Icon::Funnel,
        ChatActionId::Reply | ChatActionId::ReplyPrivately => Icon::Reply,
        ChatActionId::React => Icon::Emoji,
        ChatActionId::CopyText => Icon::Copy,
        ChatActionId::Forward => Icon::Forward,
        ChatActionId::Pin | ChatActionId::Unpin => Icon::Pin,
        ChatActionId::Undelete => Icon::Undo,
    }
}

/// The places of the groups in the menu: the entries are put in this order (each group's entries
/// in the order of the list) and a line is drawn where the group changes, so that two entries of
/// a group the list doesn't keep together still stand together.
const GROUPS: [ActionGroup; 10] = [
    ActionGroup::New,
    ActionGroup::Read,
    ActionGroup::Organize,
    ActionGroup::Manage,
    ActionGroup::Share,
    ActionGroup::Call,
    ActionGroup::Remove,
    ActionGroup::Local,
    ActionGroup::Message,
    ActionGroup::View,
];

fn rank(g: ActionGroup) -> usize {
    GROUPS.iter().position(|x| *x == g).unwrap_or(GROUPS.len())
}

/// What a conversation's menu shows: the possible entries of the conversation, in the order of
/// their groups (not the new conversation, the list's filter, nor a message's entries).
pub(crate) fn entries(s: &Session, service: ChatService, chat: &str) -> Vec<ChatAction> {
    let mut list: Vec<ChatAction> = s
        .chat_actions(service, Some(chat))
        .into_iter()
        .filter(|a| a.possible && !matches!(a.group, ActionGroup::New | ActionGroup::View | ActionGroup::Message))
        .collect();
    list.sort_by_key(|a| rank(a.group));
    list
}

pub(crate) fn pick_of(service: ChatService, chat: &str, a: &ChatAction, params: Value) -> Action {
    Action::ChatPick(Pick { service, chat: chat.to_string(), message: None, place: String::new(), id: a.id, params })
}

/// The menu of conversation `chat` of `service`: its possible entries, grouped. Nothing to offer
/// closes it at once.
pub(crate) fn chat_menu(ui: &mut Ui, s: &Session, service: ChatService, chat: &str, acts: &mut Vec<Action>) {
    let list = entries(s, service, chat);
    if list.is_empty() {
        ui.close();
        return;
    }
    // What only Quatrelle keeps comes last, under its own heading.
    let (local, list): (Vec<ChatAction>, Vec<ChatAction>) = list.into_iter().partition(|a| a.local);
    let notifications = list.iter().any(|a| a.id == ChatActionId::Notifications);
    let mut last: Option<ActionGroup> = None;
    for a in &list {
        // The calls' switch is in the Notifications' submenu while there is one.
        if a.id == ChatActionId::Calls && notifications {
            continue;
        }
        if last.is_some_and(|g| g != a.group) {
            ui.separator();
        }
        last = Some(a.group);
        if a.id == ChatActionId::Notifications {
            let calls = list.iter().find(|c| c.id == ChatActionId::Calls);
            notifications_menu(ui, service, chat, a, calls, acts);
        } else if ui.button((widgets::menu_icon(Some(icon_of(a.id))), tl!(a.id.label()))).clicked() {
            acts.push(pick_of(service, chat, a, a.params.clone()));
            ui.close();
        }
    }
    local_section(ui, service, chat, &local, acts);
}

/// Notifications ▸ the levels (the one now kept marked), then the calls' switch. The server
/// takes no "default" level, so it isn't offered.
fn notifications_menu(ui: &mut Ui, service: ChatService, chat: &str, a: &ChatAction, calls: Option<&ChatAction>, acts: &mut Vec<Action>) {
    ui.menu_button((widgets::menu_icon(Some(icon_of(a.id))), tl!(a.id.label())), |ui| notifications_items(ui, service, chat, a, calls, acts));
}

/// What the Notifications menu holds (also the ribbon's): the levels, then the calls' switch.
pub(crate) fn notifications_items(ui: &mut Ui, service: ChatService, chat: &str, a: &ChatAction, calls: Option<&ChatAction>, acts: &mut Vec<Action>) {
    let current = a.params.get("level").and_then(Value::as_str).and_then(NotifyLevel::from_code);
    for level in [NotifyLevel::All, NotifyLevel::Mentions, NotifyLevel::Never] {
        let item = egui::Button::new((widgets::menu_icon(None), tl!(level.label()))).selected(current == Some(level));
        if ui.add(item).clicked() {
            acts.push(pick_of(service, chat, a, json!({"chat": chat, "level": level.code()})));
            ui.close();
        }
    }
    if let Some(c) = calls {
        ui.separator();
        // The entry's `on` is what a click sets: the switch is on when it asks to turn off.
        let on = c.params.get("on").and_then(Value::as_bool).unwrap_or(true);
        let item = egui::Button::new((widgets::menu_icon(Some(icon_of(c.id))), tl!(c.id.label()))).selected(!on);
        if ui.add(item).clicked() {
            acts.push(pick_of(service, chat, c, c.params.clone()));
            ui.close();
        }
    }
}

/// The menu of a row: opened by the secondary click, or at `open_at` now (Shift+F10: the menu of
/// the open conversation, at its row, where it stays until it closes).
pub(crate) fn row_menu(ui: &Ui, resp: &Response, open_at: Option<Pos2>, add: impl FnOnce(&mut Ui)) {
    let id = egui::Popup::default_response_id(resp);
    let kept = id.with("at");
    if let Some(pos) = open_at {
        ui.data_mut(|d| d.insert_temp(kept, pos));
    } else if !egui::Popup::is_id_open(ui.ctx(), id) {
        ui.data_mut(|d| d.remove::<Pos2>(kept));
    }
    let mut popup = egui::Popup::context_menu(resp);
    if open_at.is_some() {
        popup = popup.open_memory(egui::SetOpenCommand::Bool(true));
    }
    if let Some(pos) = ui.data(|d| d.get_temp::<Pos2>(kept)) {
        popup = popup.at_position(pos);
    }
    popup.show(add);
}

/// The row of `chat` as its service has it.
fn name_of(s: &Session, service: ChatService, chat: &str) -> Option<String> {
    let row = match service {
        ChatService::Talk => s.talk_chats.row(chat),
        ChatService::Teams => s.teams.row(chat),
    }?;
    Some(one_line(&row.name))
}

/// Whether the conversation is a public one (its link lets anyone in).
pub(super) fn is_public(s: &Session, service: ChatService, chat: &str) -> bool {
    let row = match service {
        ChatService::Talk => s.talk_chats.row(chat),
        ChatService::Teams => s.teams.row(chat),
    };
    row.is_some_and(|r| r.kind == ChatKind::Public)
}

/// What an entry picked asks of the window: a question first for what is removed or needs a
/// text (kept in `c.asking`, drawn by [`draw_asks`]), the link copied at the next frame
/// (`c.to_copy`: nothing is opened), else the command to run (the caller runs it).
pub(crate) fn picked(c: &mut ConversationsUi, s: &mut Session, p: Pick) -> Option<Action> {
    if p.message.is_some() {
        return message::picked(c, s, p);
    }
    let a = s.chat_actions(p.service, Some(&p.chat)).into_iter().find(|a| a.id == p.id && a.possible)?;
    match p.id {
        ChatActionId::ClearHistory | ChatActionId::Leave | ChatActionId::DeleteConversation => {
            let name = name_of(s, p.service, &p.chat)?;
            c.asking = Some(Ask::Confirm { pick: p, name });
            None
        }
        ChatActionId::Rename | ChatActionId::Describe => {
            let key = if p.id == ChatActionId::Rename { "name" } else { "text" };
            let text = a.params.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            c.asking = Some(Ask::Name { pick: p, text, error: None });
            None
        }
        ChatActionId::People => crate::panes::talk::members::open(s, &p.chat),
        ChatActionId::Settings => crate::panes::talk::rules::open(s, &p.chat),
        ChatActionId::Scheduled => crate::panes::talk::later::open(s, &p.chat),
        ChatActionId::SharedItems => crate::panes::talk::shared::toggle(s, c, &p.chat),
        ChatActionId::Threads => crate::panes::talk::threads::toggle(s, c, &p.chat),
        // From a conversation of two ("Add people…"): a new group with that person.
        ChatActionId::NewChat if p.service == ChatService::Talk => {
            crate::panes::talk::members::new_group(s, c, &p.chat);
            None
        }
        ChatActionId::CopyLink => {
            let link = match p.service {
                ChatService::Talk => s.talk_link_of(&p.chat),
                ChatService::Teams => a.params.get("link").and_then(Value::as_str).map(str::to_string),
            };
            c.to_copy = link;
            None
        }
        _ => {
            let mut params = local::resolved(s, p.id, p.params)?;
            if p.id == ChatActionId::MailLink
                && let Some(o) = params.as_object_mut()
            {
                o.insert("intro".into(), json!(crate::panes::talk::link_intro()));
            }
            a.command.map(|cmd| Action::Run(cmd, params))
        }
    }
}
