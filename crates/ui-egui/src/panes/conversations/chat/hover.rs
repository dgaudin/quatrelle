// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The bar over the message the pointer is on, and the question before a deletion. The bar is
//! drawn over the message (nothing moves), on its bubble's top edge at its outer end, while the
//! pointer is on the message's row or on the bar: the six quick reactions (`teams.react`), Copy
//! (the message's words, an edit going out's when there is one, on the clipboard), and on the
//! user's own message Edit (when the box can hold it: `TeamsState::editable`; the box loads it at
//! the next frame) and Delete (asked first). In a chat the user left, Copy alone. None on a system
//! line, a message deleted, unshowable or being deleted, nor under a question or a picture shown
//! big. Delete asks "Delete this message?": Delete asks the engine to (`teams.delete`), Cancel, Esc
//! or a click outside do nothing; it isn't asked of a message no longer to be deleted here.
//!
//! What is hostile here: the message (its words are copied as text, never read as anything else).
//! What it protects: only the user's own message is offered Edit or Delete, a deletion only after
//! its question, and what the bar offers is what the engine takes (decision 17).

use egui::{Align2, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::pim::teams::{ChatMessage, MessageKind, OutKind, QUICK_REACTIONS};
use serde_json::json;

use super::{ConversationsUi, Pane, Service};
use crate::icons::Icon;
use crate::panes::conversations::menus;
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// A button's side in the bar.
const BUTTON: f32 = 28.0;
/// How far the bar comes down over the bubble's top edge: less than the bubble's margin.
const OVER: f32 = 6.0;

/// What the bar offers on a message: reactions, and on the user's own Edit and Delete (Copy
/// always).
struct Offers {
    reply: bool,
    react: bool,
    edit: bool,
    delete: bool,
}

/// What the bar offers on `m`; none on a system line, a message deleted, unshowable or being
/// deleted.
fn offers(p: &Pane, m: &ChatMessage) -> Option<Offers> {
    let deleting = p.change_of(&m.id).is_some_and(|o| matches!(o.what, OutKind::Delete { .. }));
    if m.kind != MessageKind::Message || m.deleted.is_some() || m.unshowable || deleting {
        return None;
    }
    let own = p.writable && p.is_own(m);
    let (can, service) = (p.view.can, p.view.service.chat_service());
    let replyable = match p.view.service {
        Service::Teams | Service::Talk => m.replyable,
        // Any message can be, where the user can write.
        Service::Webex => !p.view.read_only,
    };
    Some(Offers {
        reply: p.writable && can.reply && replyable,
        react: p.writable && can.react,
        edit: own && can.edit && p.s.chat_editable(service, m),
        delete: own && can.delete && p.s.chat_deletable(service, m),
    })
}

/// The bar's id: one at a time where the conversation is drawn (one stays while its ⋯ menu is open,
/// whatever the pointer goes over elsewhere).
fn bar_id(c: &ConversationsUi) -> egui::Id {
    egui::Id::unique(("teams-message-bar", &c.reading.place))
}

/// The bar over `m`, whose bubble and time are `row`, while the pointer is on the row or on the
/// bar (`Reading::hovered`: where it was at the last frame).
pub(super) fn bar(p: &Pane, c: &mut ConversationsUi, ui: &mut Ui, m: &ChatMessage, row: egui::Rect, acts: &mut Vec<Action>) {
    let was = c.reading.hovered.as_ref().filter(|(id, _)| *id == m.id).map(|(_, r)| *r);
    let ctx = ui.ctx().clone();
    let layer = egui::LayerId::new(egui::Order::Foreground, bar_id(c));
    let on_bar = was.zip(ctx.pointer_hover_pos()).is_some_and(|(r, at)| r.contains(at) && ctx.layer_id_at(at) == Some(layer));
    // The bar stays while the menu of its ⋯ is open (the pointer is on the menu then), and no other
    // message has one meanwhile.
    let menu = c.reading.more_open.as_ref().filter(|(_, popup)| egui::Popup::is_id_open(&ctx, *popup)).map(|(id, _)| *id == m.id);
    // Worked out for the message under the pointer only (whether the box can hold it is a parse).
    let hovered = menu.unwrap_or_else(|| on_bar || ui.rect_contains_pointer(row))
        && c.reading.deleting.is_none()
        && c.reading.reacting.is_none()
        && c.viewing.is_none();
    let Some(offered) = hovered.then(|| offers(p, m)).flatten() else {
        if was.is_some() {
            c.reading.hovered = None;
        }
        // Another message's menu isn't this one's to forget.
        if c.reading.more_open.as_ref().is_some_and(|(id, _)| *id == m.id) {
            c.reading.more_open = None;
        }
        return;
    };
    let t = p.t;
    // At the bubble's outer end (the right of the user's own, the left of another's), over its top
    // edge by a few points: its first line stays in sight.
    let edge = row.top() + OVER;
    let (pivot, at) =
        if p.is_own(m) { (Align2::RIGHT_BOTTOM, egui::pos2(row.right(), edge)) } else { (Align2::LEFT_BOTTOM, egui::pos2(row.left(), edge)) };
    let frame = egui::Frame::new()
        .fill(t.surface)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(4, 2))
        .shadow(egui::epaint::Shadow { offset: [0, 2], blur: 6, spread: 0, color: egui::Color32::from_black_alpha(if t.dark { 90 } else { 40 }) });
    let mut more_popup = None;
    let shown = egui::Area::new(bar_id(c)).order(egui::Order::Foreground).pivot(pivot).fixed_pos(at).constrain_to(ui.clip_rect()).show(&ctx, |ui| {
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if offered.react {
                    for emoji in QUICK_REACTIONS {
                        if reaction(ui, &t, emoji).clicked() {
                            acts.extend(p.view.service.act("react", json!({"chat": p.chat_of(m), "message": m.id, "emoji": emoji})));
                        }
                    }
                    if p.view.can.more_reactions && widgets::bar_icon_button(ui, Icon::Emoji, "More reactions", &t).clicked() {
                        c.reading.reacting = Some((m.id.clone(), Default::default()));
                    }
                    ui.add_space(2.0);
                    ui.separator();
                    ui.add_space(2.0);
                }
                if offered.reply && widgets::bar_icon_button(ui, Icon::Reply, "Reply", &t).clicked() {
                    let place = c.reading.place.clone();
                    acts.extend(menus::answer(p.s, c, &place, p.view.service.chat_service(), p.chat_of(m), &m.id));
                }
                if widgets::bar_icon_button(ui, Icon::Copy, "Copy", &t).clicked() {
                    let words = match p.change_of(&m.id) {
                        Some(o) if matches!(o.what, OutKind::Edit { .. }) => o.body.plain(),
                        _ => m.body.plain(),
                    };
                    ui.ctx().copy_text(words);
                }
                if offered.edit && widgets::bar_icon_button(ui, Icon::Edit, "Edit", &t).clicked() {
                    c.reading.edit_asked = Some(m.id.clone());
                }
                if offered.delete && widgets::bar_icon_button(ui, Icon::Delete, "Delete", &t).clicked() {
                    c.reading.deleting = Some(m.id.clone());
                }
                // ⋯ opens the menu of the secondary click, for the pointer that has none.
                let more = more_button(ui, &t);
                more_popup = Some(egui::Popup::default_response_id(&more));
                let (service, place) = (p.view.service.chat_service(), c.reading.place.as_str());
                egui::Popup::menu(&more).show(|ui| menus::message_menu(ui, p.s, service, p.chat_of(m), &m.id, place, acts));
            });
        });
    });
    c.reading.hovered = Some((m.id.clone(), shown.response.rect));
    c.reading.more_open = more_popup.map(|popup| (m.id.clone(), popup));
}

/// The secondary click on a message's bubble (Talk's or Teams') opens its menu where the pointer is, as the ⋯ of its
/// bar does: not on a system line, a deleted message, nor under a question or a picture shown big
/// (the menu is the engine's list, and closes at once when it has nothing for the message).
pub(super) fn context(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, row: egui::Rect, acts: &mut Vec<Action>) {
    let resp = ui.interact(row, egui::Id::unique(("message-menu", &c.reading.place, &m.id)), Sense::hover());
    let free = c.reading.deleting.is_none() && c.reading.reacting.is_none() && c.viewing.is_none() && c.asking.is_none();
    let at = (free && ui.rect_contains_pointer(row))
        .then(|| ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary).then(|| i.pointer.interact_pos()).flatten()))
        .flatten();
    let (service, place) = (p.view.service.chat_service(), c.reading.place.as_str());
    menus::row_menu(ui, &resp, at, |ui| menus::message_menu(ui, p.s, service, p.chat_of(m), &m.id, place, acts));
}

/// The ⋯ button at a bar's end: three dots, tinted under the pointer.
pub(crate) fn more_button(ui: &mut Ui, t: &Tokens) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), Sense::click());
    widgets::named(ui, &resp, tl!("More actions"), true, None);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover);
    }
    for dx in [-5.0, 0.0, 5.0] {
        ui.painter().circle_filled(rect.center() + vec2(dx, 0.0), 1.6, if resp.hovered() { t.text } else { t.dim });
    }
    resp.on_hover_text(tl!("More actions"))
}

/// One of the quick reactions: the emoji, tinted under the pointer.
fn reaction(ui: &mut Ui, t: &Tokens, emoji: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), Sense::click());
    widgets::named(ui, &resp, emoji, true, None);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, emoji, theme::regular(17.0), t.text);
    resp
}

/// The question before the user's message is deleted (`Reading::deleting`): Delete
/// asks the engine to; Cancel, Esc or a click outside let it be. Not asked of a message the window
/// no longer holds, or that can no longer be deleted here.
pub(super) fn delete_question(p: &Pane, c: &mut ConversationsUi, ctx: &egui::Context, acts: &mut Vec<Action>) {
    let Some(message) = c.reading.deleting.clone() else { return };
    let deletable = p.view.message(&message).and_then(|m| offers(p, m)).is_some_and(|o| o.delete);
    let Some(chat) = p.view.open.filter(|_| deletable) else {
        c.reading.deleting = None;
        return;
    };
    let t = &p.t;
    let mut answer = None;
    let modal =
        egui::Modal::new(egui::Id::unique(("teams-delete-question", &c.reading.place))).frame(crate::dialogs::dialog_frame(t)).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(tl!("Delete this message?")).font(theme::bold(18.0)).color(t.text));
            ui.add_space(4.0);
            ui.label(RichText::new(tl!("It will be deleted for everyone in this conversation.")).color(t.text));
            match p.view.service {
                // Teams keeps it, to be put back.
                Service::Teams => {}
                Service::Talk | Service::Webex => {
                    ui.label(RichText::new(tl!("This can't be undone.")).color(t.text));
                }
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button(tl!("Delete")).clicked() {
                    answer = Some(true);
                }
                if ui.button(tl!("Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
    if answer.is_none() && modal.should_close() {
        answer = Some(false);
    }
    let Some(delete) = answer else { return };
    c.reading.deleting = None;
    if delete {
        acts.extend(p.view.service.act("delete", json!({"chat": chat, "message": message})));
    }
}

/// What the window asks before it acts on a message: the deletion's question, and the emoji
/// chosen for a reaction.
pub(super) fn questions(p: &Pane, c: &mut ConversationsUi, ctx: &egui::Context, acts: &mut Vec<Action>) {
    delete_question(p, c, ctx, acts);
    emoji_question(p, c, ctx, acts);
}

/// The picker over the window for "More reactions" (`Reading::reacting`): the emoji
/// clicked is the user's reaction to that message (`react`), Esc or a click outside lets it be.
/// Not asked for a message the window no longer holds or that takes no reaction now.
fn emoji_question(p: &Pane, c: &mut ConversationsUi, ctx: &egui::Context, acts: &mut Vec<Action>) {
    let Some((message, mut picker)) = c.reading.reacting.take() else { return };
    let takes = p.view.message(&message).and_then(|m| offers(p, m)).is_some_and(|o| o.react);
    let Some(chat) = p.view.open.filter(|_| takes) else { return };
    let t = &p.t;
    let mut chosen = None;
    let modal = egui::Modal::new(egui::Id::unique(("talk-react-picker", &c.reading.place))).frame(crate::dialogs::dialog_frame(t)).show(ctx, |ui| {
        chosen = crate::rich_edit::picker(ui, t, &p.s.prefs.recent_emoji, &mut picker);
    });
    match chosen {
        Some(emoji) => acts.extend(p.view.service.act("react", json!({"chat": chat, "message": message, "emoji": emoji}))),
        None if !modal.should_close() => c.reading.reacting = Some((message, picker)),
        None => {}
    }
}
