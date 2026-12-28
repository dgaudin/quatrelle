// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message being written: its form (from, to, cc, bcc, subject), its ribbon and its body.

use std::panic::{AssertUnwindSafe, catch_unwind};

use quatrelle_engine::{FieldId, SendBlock};

use super::*;
use crate::dialogs::people_field::{COMPOSE_FIELDS, accepts_of};

mod across;
pub(crate) mod dragged;
mod find;
mod follow_up;
mod links;
mod merge;
mod quote;
pub(super) mod sender;
mod sending;
mod subject;
mod tables;
mod tips;
pub(crate) use across::Across;
#[cfg(test)]
pub(crate) use across::AcrossState;
pub(crate) use find::{Ask as FindAsk, ComposeFinds, ask as ask_find};
#[cfg(test)]
pub(crate) use find::{Said as FindSaid, subject_id, text_id as find_text_id, with_id as find_with_id};
pub(crate) use follow_up::{follow_up_about, follow_up_label, follow_up_menu};
pub(crate) use merge::MergeUi;
/// What the summary of a mail merge says as the band does.
pub(crate) mod merge_words {
    pub(crate) use super::merge::{as_they_are, left_out, twice};
}
pub(crate) use quote::QuoteEditors;
#[cfg(test)]
pub(crate) use quote::cell_box;
#[cfg(test)]
pub(crate) use sending::send_block_lines;
pub(crate) use sending::{delay_menu, parse_local, send_block_text, when_menu};
use sending::{send_block_bar, send_button, send_col};

/// The fields a choice dialog may ask about: the message's own, and From's other address (whose
/// name Send never waits on: it isn't one of [`COMPOSE_FIELDS`]).
const CHOICE_FIELDS: [&str; 5] = [COMPOSE_FIELDS[0], COMPOSE_FIELDS[1], COMPOSE_FIELDS[2], COMPOSE_FIELDS[3], "from"];

/// Height of an attachment chip.
pub(super) const CHIP_H: f32 = 42.0;

/// The labels' column: as wide as the widest label button in the language shown, plus the gap
/// after it (upstream #376: in Russian "Скрытая копия" ran into its field, the column as wide as
/// "Копия").
pub(super) fn label_w(ui: &Ui) -> f32 {
    ["From", "To", "Cc", "Bcc", "Replies to", "Subject"].iter().map(|l| widgets::field_button_w(ui, l, *l == "From")).fold(0.0, f32::max) + 8.0
}

pub(super) const ROW_H: f32 = crate::widgets::FIELD_ROW_H;

/// A field box drawn the way Outlook's are: no frame, a line under it (the accent while typing).
pub(super) fn underlined(ui: &mut Ui, t: &Tokens, edit: egui::TextEdit<'_>) -> egui::Response {
    let r = ui.add_sized(vec2(ui.available_width(), ROW_H - 4.0), edit.frame(egui::Frame::NONE).align(egui::Align2::LEFT_CENTER));
    let y = r.rect.bottom();
    let color = if r.has_focus() { t.accent } else { t.border };
    ui.painter().line_segment([egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)], egui::Stroke::new(1.0, color));
    r
}

/// A label button that opens a menu: its label and a small drawn chevron, centred together.
pub(super) fn label_button_menu(ui: &mut Ui, t: &Tokens, label: &str, enabled: bool, menu: bool) -> egui::Response {
    crate::widgets::field_button(ui, t, label, enabled, menu)
}

/// Voting buttons: Outlook's usual sets, in the interface's language, or the sender's own,
/// separated by semicolons.
pub(crate) fn voting_menu(ui: &mut Ui, t: &Tokens, c: &mut quatrelle_engine::Compose) {
    ui.set_min_width(260.0);
    for set in [["Approve", "Reject", ""], ["Yes", "No", ""], ["Yes", "No", "Maybe"]] {
        let choices: Vec<String> = set.iter().filter(|x| !x.is_empty()).map(|x| tl!(x).to_string()).collect();
        let joined = choices.join(";");
        if ui.radio(c.voting == joined, choices.join(" · ")).clicked() {
            c.voting = joined;
            ui.close();
        }
    }
    ui.separator();
    ui.label(RichText::new(tl!("Your own choices, separated by semicolons")).color(t.dim).small());
    ui.add(egui::TextEdit::singleline(&mut c.voting).desired_width(240.0).char_limit(500));
    if !c.voting.is_empty() && ui.button(tl!("No voting buttons")).clicked() {
        c.voting.clear();
        ui.close();
    }
}

/// To, Cc, Bcc or Replies to: the contacts field over the message's own text (`name` is the
/// field's, as Check Names knows it). Whether its book button was pressed.
#[allow(clippy::too_many_arguments)]
fn people_row(
    ui: &mut Ui,
    st: &mut UiState,
    c: &mut quatrelle_engine::Compose,
    name: &'static str,
    label: &str,
    hint: &str,
    focus: bool,
    can_expand: bool,
    acts: &mut Vec<Action>,
) -> bool {
    let t = st.tokens;
    let field = FieldId { window: c.id, name };
    let untouched = c.untouched();
    let value = match name {
        "to" => &mut c.to,
        "cc" => &mut c.cc,
        "bcc" => &mut c.bcc,
        _ => &mut c.reply_to,
    };
    // Select Names has rows for To, Cc and Bcc: Replies to keeps its label alone.
    let book = name != "replyTo";
    let drawn = st.people.draw(ui, &t, field, Some(&c.account), accepts_of(field.name), label, hint, value, focus, can_expand, book, acts);
    // The field spelling a name it knows isn't the owner writing: a reply left as it came still
    // simply goes when another message is read, instead of being filed as a draft.
    if drawn.normalised && untouched {
        c.started = Some(c.fingerprint());
    }
    drawn.book
}

/// The message being written, in a window of its own. Whether Esc was pressed to close it
/// (upstream #377): the window's to do, as its title bar's close.
pub fn compose_window(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) -> bool {
    compose(s, st, ui, acts, true)
}

/// Whether Esc was pressed to close it, in a window of its own ([`escape`]); in the main window
/// it's closed here, as there's no window to close.
pub(super) fn compose(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>, in_window: bool) -> bool {
    let t = st.tokens;
    let area = ui.max_rect();
    // Where this message is drawn, for the keys that send it (its own, not those of a box beside
    // it): only the one in the window, never one in a window of its own.
    if !in_window {
        st.compose_area = Some((ui.ctx().cumulative_pass_nr(), area));
    }
    attach_dropped(ui, &t, acts);
    dragged::onto_message(ui, &t, acts);
    // Where there are no windows of their own (the browser), the other messages being written
    // are a click away above this one.
    if !in_window && !s.composes.is_empty() && ui.ctx().embed_viewports() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tl!("Also being written:")).color(t.dim).small());
            for c in &s.composes {
                let subject = if c.subject.trim().is_empty() { tl!("Untitled").to_string() } else { c.subject.trim().to_string() };
                if ui.small_button(subject).clicked() {
                    acts.push(Action::Run("compose.activate", json!({"id": c.id})));
                }
            }
        });
    }
    // From offers the accounts that can send (and the one it's from, whatever it is).
    let from = s.compose.as_ref().map(|c| c.account.clone()).unwrap_or_default();
    let senders: Vec<quatrelle_engine::Sender> =
        s.senders().into_iter().filter(|x| x.account == from || s.send_block(&x.account).is_none()).collect();
    // Mail goes only from an account that can send it (none set up, or a data file, can't).
    let blocked = s.compose_send_block();
    let blocked_text = blocked.map(send_block_text).or_else(|| s.compose.as_ref().and_then(|c| s.cloud_busy(c)).map(links::said));
    // The message's fields and From's other address made ready (chips from their text, the
    // names the directory settled, suggestions for what's typed), and the choice a name several
    // people fit waits for (From's menu stays open under it).
    let mut choosing = false;
    if let Some((id, account)) = s.compose.as_ref().map(|c| (c.id, c.account.clone())) {
        st.people.prepare_compose(s, id, &account);
        prepare_other(&mut st.people, s, ui.ctx(), id, &account);
        st.people.choice_dialog(ui.ctx(), &t, s, id, &CHOICE_FIELDS, acts);
        choosing = s.name_choice_for(other_field(id)).is_some();
    }
    // What in the message takes Esc (upstream #377), now the fields' suggestions are made for
    // what's typed: people suggested, a chip selected, a card, a mention's list.
    let held = st.people.holds_escape() || st.editor.as_ref().is_some_and(|e| e.mentions.showing());
    // A list's card offers Expand only where there's a directory to ask (an Exchange account).
    let can_expand = s.compose.as_ref().is_some_and(|c| s.directory_account(Some(&c.account)).is_some());
    let clock = s.clock;
    // Delay Delivery holds mail in the Outbox, which only a server account's sends from.
    let can_delay = s.compose.as_ref().and_then(|c| s.account(&c.account)).is_some_and(|a| !a.is_local());
    let can_vote = s.compose.as_ref().and_then(|c| s.account(&c.account)).is_some_and(|a| a.config.ews.is_some());
    // Encrypt and Sign, for an account with a certificate or an OpenPGP key; with both, which
    // of the two (and what Automatic takes, worked out as the recipients change).
    let has_cert = s.compose.as_ref().is_some_and(|c| s.identity(&c.account).is_some());
    let has_pgp = s.compose.as_ref().is_some_and(|c| s.pgp_active(&c.account));
    let reach = if has_cert || has_pgp { s.encryption_reach() } else { None };
    // Encrypted with OpenPGP, to someone without a key it can be encrypted to: not sent, and
    // said whom for (the engine refuses it too). S/MIME says its own (Exchange's address book
    // may have the certificate).
    let no_key_for =
        reach.as_ref().filter(|r| r.scheme == quatrelle_engine::Scheme::Pgp).map(without_short).filter(|m| !m.is_empty()).map(|m| m.join(", "));
    // Either way, to someone whose key is RSA too short to keep it private: not sent, and said
    // whose key and how long (the engine refuses it too).
    let too_short = reach.as_ref().filter(|r| !r.short.is_empty()).map(short_keys);
    let assistant = !s.prefs.llm_url.trim().is_empty();
    let written = s.has_written_text();
    let recent_emoji = s.prefs.recent_emoji.clone();
    let templates = s.templates();
    let signatures = s.signatures();
    let quote_words = s.quote_words.clone();
    let cloud = s.compose.as_ref().is_some_and(|c| !s.cloud_accounts(&c.account).is_empty());
    let merging = merge::prepare(s, st);
    // One person's message is shown rather than the text.
    let previewing = merging.as_ref().is_some_and(|m| m.person.is_some());
    // Out of the session while its form is drawn, so that the original under a reply can be
    // drawn from the session as the reading pane draws a message; put back after, on every way
    // out of this.
    let Some(mut taken) = s.compose.take() else { return false };
    // The editor's state belongs to one message.
    let mut ed = match st.editor.take() {
        Some(e) if e.id == taken.id => e,
        _ => rich_edit::Editor::new(taken.id),
    };
    let mut quote_eds = std::mem::take(&mut st.quote_editors);
    // Drawn under `catch_unwind`: a panic in it must not leave the message out of the session.
    let ran = catch_unwind(AssertUnwindSafe(|| {
        #[cfg(test)]
        st.panic_at(crate::app::PanicAt::Form);
        let c = &mut taken;
        // The block of the original with the cursor, while there is one: the ribbon works on it.
        let quote_cell = st.quote_focus.filter(|(id, _)| *id == c.id && c.quote.is_some()).map(|(_, n)| n);
        // Why it couldn't go: over the message, in its own window when it has one.
        if let Some(msg) = st.compose_alert.clone() {
            let modal = egui::Modal::new(egui::Id::unique(("compose-alert", c.id))).frame(crate::dialogs::dialog_frame(&t)).show(ui.ctx(), |ui| {
                ui.set_width(380.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Warning, t.warn);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tl!("Quatrelle")).font(theme::bold(16.0)).color(t.text));
                        let mut text = if msg == "add at least one recipient" {
                            tl!("Add at least one name in To, Cc or Bcc before sending.").to_string()
                        } else if msg == "Looking for these recipients' certificates in the Exchange address book: send it again in a moment." {
                            tl!("Looking for these recipients' certificates in the Exchange address book: send it again in a moment.").to_string()
                        } else {
                            msg.clone()
                        };
                        if let Some(first) = text.get(..1) {
                            text = first.to_uppercase() + text.get(1..).unwrap_or_default();
                        }
                        if !text.ends_with('.') {
                            text.push('.');
                        }
                        ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
                    });
                });
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Enter is OK; not the Ctrl+Enter that tried to send and brought it up.
                    let ok = ui.button(tl!("OK")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.command);
                    // Not sent for want of an account: one can be added from here.
                    let add = blocked.is_some_and(|b| b != SendBlock::NoOutgoingServer && blocked_text.as_deref() == Some(msg.as_str()))
                        && ui.button(tl!("Add an account")).clicked();
                    if add {
                        acts.push(Action::Dialog(crate::Dialog::add_account()));
                    }
                    ok || add
                })
                .inner
            });
            if modal.inner || modal.should_close() {
                st.compose_alert = None;
            }
        }
        // A newly opened message: start in To (new mail) or the body (replies).
        let fresh = st.compose_shown.insert(c.id);
        let focus_to = fresh && c.to.trim().is_empty();
        let focus_body = fresh && !focus_to;
        let send = |c: &quatrelle_engine::Compose, alert: &mut Option<String>, acts: &mut Vec<Action>| {
            if let Some(why) = too_short.as_ref().filter(|_| c.encrypt && blocked.is_none()) {
                *alert = Some(why.clone());
                return;
            }
            if let Some(names) = no_key_for.as_ref().filter(|_| c.encrypt && blocked.is_none()) {
                *alert = Some(tf!(
                    "It can't be sent encrypted: there's no usable OpenPGP key for {names}. Their key comes with their mail, or can be imported in File › Info › Security; or turn Encrypt off to send it unencrypted.",
                    names = names
                ));
                return;
            }
            // From an account that can't send: Send says why (not first ask about the subject).
            if c.subject.trim().is_empty() && blocked.is_none() {
                acts.push(Action::Dialog(crate::Dialog::EmptySubject));
            } else {
                acts.push(Action::Run("compose.send", json!({})));
            }
        };
        // A key the main window took for this message (Ctrl+Enter or Alt+S, the keyboard in it).
        let pass = ui.ctx().cumulative_pass_nr();
        let confirmed = st.send_confirmed.take_if(|id| *id == c.id).is_some();
        let keyed = match st.send_asked {
            Some((id, at)) if id == c.id => {
                st.send_asked = None;
                at.saturating_add(3) > pass
            }
            _ => false,
        };
        // Alt+S sends, as in Outlook; in a window of its own the main window's shortcuts don't reach
        // it, so Ctrl+Enter and Ctrl+S are the message's own there.
        if !c.sending {
            let (alt_s, send_key, save_key, spelling) = ui.input_mut(|i| {
                (
                    consume_exact(i, egui::Modifiers::ALT, egui::Key::S),
                    in_window && consume_exact(i, egui::Modifiers::COMMAND, egui::Key::Enter),
                    in_window && consume_exact(i, egui::Modifiers::COMMAND, egui::Key::S),
                    consume_exact(i, egui::Modifiers::NONE, egui::Key::F7),
                )
            });
            // Ctrl+Enter in a window of its own asks first, or does nothing, as set (the main window
            // does the same for a message beside the list); Alt+S sends as ever.
            let ctrl_enter = s.prefs.ctrl_enter;
            if alt_s || keyed || confirmed || (send_key && ctrl_enter == quatrelle_engine::CtrlEnter::Send) {
                send(c, &mut st.compose_alert, acts);
            } else if send_key && ctrl_enter == quatrelle_engine::CtrlEnter::Ask {
                acts.push(Action::Dialog(crate::Dialog::CtrlEnter { remember: false }));
            }
            if save_key {
                acts.push(Action::Run("compose.saveDraft", json!({})));
            }
            if spelling {
                acts.push(Action::Dialog(crate::Dialog::spelling()));
            }
        }
        // The typefaces the text is set in (Arial, Calibri…), from the system when it has them, so
        // the text shows as it will be read.
        let typefaces = c.styles.palette.iter().filter_map(|s| s.font.clone()).chain(c.typed.font.clone());
        for name in crate::look::typefaces::wanted(ui.ctx(), typefaces) {
            acts.push(Action::LoadTypeface(name));
        }
        // The subject's spelling is checked as the message's is (its language, the words let be).
        let subject_check = crate::spellcheck::Check { skip: Vec::new(), ..rich_edit::check_for(c) };
        egui::Frame::new().inner_margin(Margin { left: 16, right: 16, top: 8, bottom: 12 }).show(ui, |ui| {
            // The ribbon, as Outlook's message window has it: its tabs, with Save (and in a window
            // Pop in and Discard) small at their right; where windows can't open (the browser),
            // messages stay in the reading pane.
            let input = rich_edit::RibbonInput {
                signatures: &signatures,
                quote_words: &quote_words,
                clock: &clock,
                can_delay,
                can_vote,
                has_cert,
                has_pgp,
                scheme_now: reach.as_ref().map(|r| r.scheme),
                in_window,
                can_pop: !ui.ctx().embed_viewports(),
                assistant,
                written,
                recent_emoji: &recent_emoji,
                templates: &templates,
                cloud,
            };
            // In the reading pane, Pop out and Discard where they're seen, as Outlook's reply there
            // has them (a window has them small beside its tabs); Rewrite beside them, with a
            // language model set (in a window, it's on the Message tab).
            if !in_window {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if input.can_pop
                        && widgets::pill_button(ui, Icon::PopOut, "Pop out", &t).on_hover_text(tl!("Write it in a window of its own")).clicked()
                    {
                        acts.push(Action::Run("compose.popOut", json!({})));
                    }
                    if widgets::pill_button(ui, Icon::Delete, "Discard", &t).clicked() {
                        acts.push(Action::Run("compose.discard", json!({})));
                    }
                    if input.assistant {
                        let r = widgets::menu_pill(ui, Icon::Drafts, "Rewrite", &t, rich_edit::rewrite_on(c, written), false)
                            .on_hover_text(tl!("Have the language model set in Options rewrite what you wrote"));
                        let r = if written { r } else { r.on_disabled_hover_text(tl!("Type your text first")) };
                        let mut asked = false;
                        egui::Popup::menu(&r).show(|ui| asked = rich_edit::rewrite_choices(ui, acts, Some(&ed.sel)));
                        if asked {
                            ed.refocus = Some(ed.sel.clone());
                        }
                    }
                });
                ui.add_space(6.0);
            }
            egui::Frame::new().fill(t.chrome).corner_radius(6).inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let on_quote =
                    quote_cell.and_then(|n| quote::with_cell(c, &mut quote_eds, n, |c, ed| rich_edit::compose_ribbon(ui, &t, ed, c, &input, acts)));
                if on_quote.is_none() {
                    rich_edit::compose_ribbon(ui, &t, &mut ed, c, &input, acts);
                }
            });
            // Find and Replace: the ribbon's and the keys' asks, and the box over the message.
            find::before(st, ui, c, &mut ed, &mut quote_eds, in_window, ui.max_rect());
            super::assistant::rewrite_panel(&t, ui, c, &mut ed, acts);
            if let Some(b) = blocked {
                ui.add_space(4.0);
                send_block_bar(ui, &t, b, acts);
            }
            if let Some(e) = &c.error {
                ui.add_space(4.0);
                let error = crate::i18n::error(e);
                if c.maybe_sent {
                    // The server never said whether it took it: it may have gone (never "Not sent"),
                    // and how to find out before sending it again.
                    egui::Frame::new().fill(t.warn.gamma_multiply(0.12)).corner_radius(6).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                        ui.label(RichText::new(tf!("It may have been sent: {error}", error = error)).color(t.text));
                        ui.label(
                            RichText::new(tl!(
                                "Before sending it again, ask who it was for, or look for it in Sent Items if your server keeps a copy there"
                            ))
                            .color(t.text),
                        );
                    });
                } else {
                    egui::Frame::new().fill(t.danger.gamma_multiply(0.12)).corner_radius(6).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                        ui.label(RichText::new(tf!("Not sent: {error}", error = error)).color(t.danger));
                    });
                }
            }
            // Ctrl+K: Outlook's Check Names on every field, anywhere but in the text (where it makes
            // a link) and a contacts field, From's other address among them (which checks itself).
            if !c.sending
                && st.people.open_field().is_none()
                && !ui.memory(|m| m.has_focus(rich_edit::body_id(c)))
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K))
            {
                acts.push(Action::Run("compose.checkNames", json!({})));
            }
            ui.add_space(6.0);
            // Its messages being made: how far, and a way out, though nothing else of it can change.
            if let Some(m) = merging.as_ref().filter(|_| c.sending) {
                merge::band(ui, st, c, &mut ed, m, acts);
                ui.add_space(6.0);
            }
            ui.add_enabled_ui(!c.sending, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                // Send beside the address rows (From, To, Cc and Bcc when shown).
                let rows = if c.show_cc { 4.0 } else { 3.0 };
                let height = rows * ROW_H + (rows - 1.0) * 6.0;
                // The labels' column as wide as its widest label in the language shown, for
                // every row of the form (upstream #376). Measured before the write, which
                // field_button_w reads.
                let column = label_w(ui);
                ui.data_mut(|d| d.insert_temp(widgets::label_column_id(), column));
                ui.horizontal_top(|ui| {
                    if send_button(ui, &t, height, c.sending, blocked_text.as_deref()).clicked() {
                        send(c, &mut st.compose_alert, acts);
                    }
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| from_row(ui, &t, c, &senders, &mut st.people, choosing, acts));
                        // To, Cc and Bcc are the contacts field; their buttons open the address book,
                        // as in Outlook.
                        let mut book = None;
                        // (A mail merge's to a file's people: those, rather than names typed.)
                        if !merging.as_ref().is_some_and(|m| merge::file_row(ui, &t, c, m))
                            && people_row(ui, st, c, "to", "To", "Names <addresses>, separated by ; or ,", focus_to, can_expand, acts)
                        {
                            book = Some("to");
                        }
                        if people_row(ui, st, c, "cc", "Cc", "", false, can_expand, acts) {
                            book = Some("cc");
                        }
                        if c.show_cc && people_row(ui, st, c, "bcc", "Bcc", "Hidden from the other recipients", false, can_expand, acts) {
                            book = Some("bcc");
                        }
                        if let Some(name) = book {
                            acts.push(Action::Dialog(crate::Dialog::select_names(c, name)));
                        }
                    });
                });
                ui.data_mut(|d| d.remove::<f32>(widgets::label_column_id()));
                if c.show_reply_to || !c.reply_to.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(send_col(ui));
                        ui.vertical(|ui| {
                            people_row(ui, st, c, "replyTo", "Replies to", "Where replies go instead of to you", false, can_expand, acts);
                        });
                    });
                }
                merge::follow_cursor(ui, st, c, &ed);
                if let Some(m) = merging.as_ref().filter(|_| !c.sending) {
                    merge::band(ui, st, c, &mut ed, m, acts);
                }
                ui.horizontal(|ui| {
                    ui.add_space(send_col(ui));
                    if previewing {
                        ui.vertical(|ui| merge::subject(ui, st));
                        return;
                    }
                    // `@` and a letter open the To field's people, as in the text.
                    let lit = st.compose_find.subject_lit(ui.ctx(), c.id);
                    ui.vertical(|ui| subject::row(ui, s, &t, c, &subject_check, lit));
                });
                // With an OpenPGP key: whether everyone in it can receive it encrypted, and who can't.
                if let Some(r) = reach.as_ref().filter(|r| has_pgp && r.recipients > 0) {
                    ui.horizontal(|ui| {
                        ui.add_space(send_col(ui) + label_w(ui));
                        encryption_line(ui, &t, r, c.encrypt);
                    });
                }
                if !c.attachments.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(send_col(ui) + label_w(ui));
                        let mut remove = None;
                        ui.vertical(|ui| {
                            // Wrapped into rows, scrolling past two, as Outlook's are.
                            let n = c.attachments.len();
                            widgets::chip_grid(ui, egui::Id::unique(("compose-attachments", c.id)), n, 220.0, 320.0, 28.0, 2, |ui, i, w| {
                                let Some(a) = c.attachments.get(i) else { return };
                                let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
                                let x_rect = Rect::from_center_size(egui::pos2(rect.right() - 15.0, rect.center().y), vec2(22.0, 22.0));
                                let x = ui.interact(x_rect, resp.id.with("remove"), Sense::click()).on_hover_text(tl!("Remove"));
                                widgets::named(ui, &x, &format!("{}: {}", tl!("Remove"), a.name), true, None);
                                let p = ui.painter();
                                p.rect(
                                    rect,
                                    4.0,
                                    if resp.hovered() { t.hover_row } else { t.surface },
                                    egui::Stroke::new(1.0, t.faint.gamma_multiply(0.55)),
                                    egui::StrokeKind::Inside,
                                );
                                if x.hovered() {
                                    p.rect_filled(x_rect, 3.0, t.hover);
                                }
                                icons::paint(p, icons::centered(x_rect, 11.0), Icon::Close, if x.hovered() { t.text } else { t.dim });
                                let ir = Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), vec2(14.0, 14.0));
                                icons::paint(p, ir, Icon::Attach, t.dim);
                                let text = format!("{} ({})", a.name, widgets::human_size(a.data.len()));
                                let g = widgets::one_line(ui, &text, theme::regular(12.0), t.text, x_rect.left() - 4.0 - (ir.right() + 6.0));
                                p.galley(egui::pos2(ir.right() + 6.0, rect.center().y - g.size().y / 2.0), g, t.text);
                                // A double-click, or Open in its right-click menu, opens the file as
                                // one in a message read does (upstream #77ad7279f).
                                if resp.double_clicked() && !x.hovered() {
                                    acts.push(Action::OpenComposeAttachment(i));
                                }
                                resp.on_hover_text(a.name.clone()).context_menu(|ui| {
                                    if ui.button(tl!("Open")).clicked() {
                                        acts.push(Action::OpenComposeAttachment(i));
                                        ui.close();
                                    }
                                    if c.from_cloud.iter().any(|(name, _, _)| *name == a.name) && ui.button(tl!("Share a Link Instead")).clicked() {
                                        acts.push(Action::Run("compose.copyToLink", json!({"index": i})));
                                        ui.close();
                                    }
                                    if ui.button(tl!("Remove")).clicked() {
                                        remove = Some(i);
                                        ui.close();
                                    }
                                });
                                if x.clicked() {
                                    remove = Some(i);
                                }
                            });
                            // A photo that says where it was taken (looked at once per set of files).
                            let size: usize = c.attachments.iter().map(|a| a.data.len()).sum();
                            let id = egui::Id::unique(("photo-place", c.id, n, size));
                            let placed = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_else(|| {
                                let v = c.attachments.iter().any(|a| mime::without_location(&a.data).is_some());
                                ui.data_mut(|d| d.insert_temp(id, v));
                                v
                            });
                            if placed {
                                let note = if s.prefs.keep_photo_location {
                                    tl!("These photos say where they were taken, and go that way (File › Options › Safety)")
                                } else {
                                    tl!("Where these photos were taken is left out as they're sent")
                                };
                                ui.label(RichText::new(note).color(t.faint).small());
                            }
                        });
                        if let Some(i) = remove {
                            acts.push(Action::Run("compose.removeAttachment", json!({"index": i})));
                        }
                    });
                }
                links::link_chips(ui, &t, c, acts);
                ui.add_space(4.0);
                let sep = ui.available_rect_before_wrap();
                ui.painter().line_segment([sep.left_top(), sep.right_top()], egui::Stroke::new(1.0, t.border));
                ui.add_space(8.0);
                // MailTips bar above the body, when the server has something to say about the current
                // recipients.
                tips::draw_tips(s, st, ui, c);
                let body_id = rich_edit::body_id(c);
                // The keys of a selection across the text and the original's blocks, before any of
                // their text boxes sees them.
                across::before(st, ui, c, &mut ed, &mut quote_eds);
                let quote_cell = st.quote_focus.filter(|(id, _)| *id == c.id && c.quote.is_some()).map(|(_, n)| n);
                // A picture pasted goes in as a picture: a screenshot (the window reads it off the
                // clipboard when there's no text there, and Ctrl+V comes as the picture), or one
                // copied from a web page, which comes with its HTML alone (a picture, no text). Into
                // the block of the original with the cursor, when one has it.
                let in_quote = quote_cell.is_some_and(|n| ui.memory(|m| m.has_focus(quote::cell_box(c.id, n))));
                let paste = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
                if ui.memory(|m| m.has_focus(body_id)) || in_quote {
                    // A paste taken for a picture that couldn't be read: its text, pasted as text.
                    let unpasted = ed.pastes.unpasted.take();
                    let again = unpasted.is_some();
                    if let Some(text) = unpasted {
                        ui.input_mut(|i| i.events.push(egui::Event::Paste(text)));
                    }
                    let shots: Vec<Vec<u8>> = ui.input(|i| {
                        i.events
                            .iter()
                            .filter_map(|e| match e {
                                egui::Event::PasteImage(img) => crate::reading::png_of(img),
                                _ => None,
                            })
                            .collect()
                    });
                    acts.extend(shots.into_iter().map(Action::PasteImage));
                    if paste && !again && rich_edit::clipboard_html_once().0.is_some_and(|h| picture_alone(&h)) {
                        // Kept until the picture is read off the clipboard: put in if none is.
                        ed.pastes.unpasted = ui.input(|i| {
                            i.events.iter().find_map(|e| match e {
                                egui::Event::Paste(s) => Some(s.replace("\r\n", "\n")),
                                _ => None,
                            })
                        });
                        log::info!("paste into the message: the clipboard's HTML is a picture alone: the picture is read off the clipboard");
                        ui.ctx().request_repaint();
                        ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
                        acts.push(Action::PastePicture);
                    }
                } else if paste {
                    log::info!("paste while a message is written, its text without the keyboard: left to what has it");
                }
                egui::ScrollArea::vertical().auto_shrink(false).id_salt("compose-body").show(ui, |ui| {
                    if previewing {
                        return merge::text(ui, st);
                    }
                    // Replies start above the quoted text. The `@…` in the text opens the same
                    // list of people the To field offers.
                    let mention_account = c.account.clone();
                    let mention_window = c.id;
                    let mut suggest_mentions = |typed: &str| {
                        s.people_suggest(
                            quatrelle_engine::FieldId { window: mention_window, name: "to" },
                            Some(&mention_account),
                            &quatrelle_engine::model::addr::Accepts::RECIPIENTS,
                            typed,
                        )
                    };
                    rich_edit::body(ui, &t, &mut ed, c, focus_body.then_some(0), acts, Some(&mut suggest_mentions));
                    if ui.memory(|m| m.has_focus(body_id)) {
                        st.quote_focus = None;
                    }
                    let mut drawn: Vec<(usize, rich_edit::Drawn)> = ed.drawn.clone().map(|d| (0, d)).into_iter().collect();
                    // The original, as it came, under the text: changed where it stands.
                    drawn.extend(quote::show(s, st, ui, c, &mut quote_eds, acts));
                    // The find selected, brought into view.
                    find::reveal(st, ui, c, &ed, &quote_eds);
                    // A selection that goes on from one of these texts into others.
                    across::after(st, ui, c, &mut ed, &mut quote_eds, drawn);
                });
            });
        });
    }));
    // Put back on every way out, a panic included; the panic is for the frame's guard.
    if let Err(payload) = ran {
        st.caught.keep(payload);
    }
    // Those of messages no longer being written go.
    quote_eds.retain(|(id, _), _| *id == taken.id || s.composes.iter().any(|c| c.id == *id));
    st.compose_find.keep(|id| id == taken.id || s.composes.iter().any(|c| c.id == id));
    st.quote_editors = quote_eds;

    s.compose = Some(taken);
    // MailTips: what the server says about the recipients, asked again when this set hasn't
    // been asked about yet (the strip draws from the answer frame after frame); never while an
    // address is being typed (each letter asked the server again): once it's written.
    let typing = s
        .compose
        .as_ref()
        .is_some_and(|c| ["to", "cc", "bcc"].into_iter().any(|name| !st.people.typing(FieldId { window: c.id, name }).trim().is_empty()));
    if !typing && s.mail_tips_wanted() {
        acts.push(Action::Run("compose.mailTips", json!({})));
    }
    // One person's message shown: its signature and its tables, likewise.
    if previewing && let Err(payload) = catch_unwind(AssertUnwindSafe(|| merge::drawn_in(s, st, ui))) {
        st.caught.keep(payload);
    }
    // A signature written in HTML, drawn where it stands in the text (with the whole session at
    // hand again).
    if !previewing
        && let Some(c) = s.compose.as_ref()
        && let Err(payload) = catch_unwind(AssertUnwindSafe(|| rich_edit::draw_signature(s, st, ui, &mut ed, c)))
    {
        st.caught.keep(payload);
    }
    // Tables pasted in, drawn where their text stands (issue #268), as the signature is.
    if !previewing
        && let Some(c) = s.compose.as_ref()
        && let Err(payload) = catch_unwind(AssertUnwindSafe(|| tables::draw(s, st, ui, &mut ed, c)))
    {
        st.caught.keep(payload);
    }
    // Whether Esc was pressed to close this message (upstream #377), once nothing in it takes
    // it first (held, from the frame's start).
    let escaped = escape(ui, st, ed.id, in_window, area, held);
    st.editor = Some(ed);
    // In the main window, closed as its window would be: asked about first once written in.
    if escaped && !in_window {
        acts.push(if s.compose_written() {
            Action::Dialog(crate::Dialog::SaveChanges)
        } else {
            Action::Run("compose.close", json!({"save": false}))
        });
    }
    escaped
}

/// Whether Esc was pressed to close the message being written, as Outlook's does (upstream
/// #377): pressed in its window, or in the main window while the keyboard is in it. Not while it
/// has something else to do there, as of the frame before (egui lets go of the keyboard as Esc
/// comes, before anything is drawn): people suggested, a chip selected, a card, a list or menu
/// open, a dialog over it, a mention's people. `area`: where the message is drawn; `held`: what
/// in it takes Esc. Whether it was pressed to close it.
fn escape(ui: &Ui, st: &UiState, id: u64, in_window: bool, area: egui::Rect, held: bool) -> bool {
    let ctx = ui.ctx();
    let ready_id = egui::Id::unique(("compose-escape", id));
    let ready = ctx.data(|d| d.get_temp::<bool>(ready_id)).unwrap_or(false);
    let pressed = ready && !held && st.dialog.is_none() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    // Whether the keyboard is in it (a text box's visible part, which a long text scrolls past).
    let keys_here =
        in_window || ctx.memory(|m| m.focused()).and_then(|f| ctx.read_response(f)).is_some_and(|r| area.contains(r.interact_rect.center()));
    let ready = keys_here && !held && st.dialog.is_none() && !egui::Popup::is_any_open(ctx);
    ctx.data_mut(|d| d.insert_temp(ready_id, ready));
    pressed
}

/// Whether `key` was pressed with `modifiers` and no others, taken from the input if so. egui's
/// `consume_key` takes it with Shift or Alt held besides: Alt+Shift+S sent the message being
/// written, and Ctrl+Shift+Enter or Ctrl+Alt+Enter one in a window of its own, where the main
/// window's keys are exact.
fn consume_exact(i: &mut egui::InputState, modifiers: egui::Modifiers, key: egui::Key) -> bool {
    let mut found = false;
    i.events.retain(|e| {
        let hit = !found && matches!(e, egui::Event::Key { key: k, pressed: true, modifiers: m, .. } if *k == key && m.matches_exact(modifiers));
        found |= hit;
        !hit
    });
    found
}

/// Whether HTML copied holds a picture and no text (a picture copied from a web page): the
/// picture is what's meant, not its address.
pub(crate) fn picture_alone(html: &str) -> bool {
    html.to_ascii_lowercase().contains("<img")
        && quatrelle_engine::mime::pasted_html(html).0.replace(quatrelle_engine::mime::rich::PICTURE, "").trim().is_empty()
}

/// Files dragged from the desktop onto the message are attached (read from where they are, as
/// Attach File reads them); while they're held over it, its edge says it takes them. In the
/// browser a dropped file has no path to read from, and nothing is attached.
fn attach_dropped(ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    let (hovering, dropped) = ui.ctx().input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
    if hovering {
        ui.painter().rect_stroke(ui.max_rect().shrink(2.0), 6.0, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
    }
    let paths: Vec<std::path::PathBuf> = dropped.iter().take(100).filter(|f| f.path().is_absolute()).map(|f| f.path().to_path_buf()).collect();
    if !paths.is_empty() {
        acts.push(Action::AttachPaths(paths));
    }
}

/// The recipients who can't receive it encrypted for another reason than a key too short.
fn without_short(r: &quatrelle_engine::Reach) -> Vec<String> {
    r.missing.iter().filter(|m| !r.short.iter().any(|(who, _)| who == *m)).cloned().collect()
}

/// Why it can't go encrypted to those whose RSA key is too short: one sentence each.
fn short_keys(r: &quatrelle_engine::Reach) -> String {
    r.short
        .iter()
        .map(|(who, bits)| {
            if r.scheme == quatrelle_engine::Scheme::Pgp {
                tf!(
                    "{who}'s OpenPGP key is {bits} bits, too short to keep the message private: ask them for a new key, or turn Encrypt off to send it unencrypted.",
                    who = who,
                    bits = bits
                )
            } else {
                tf!(
                    "{who}'s key is {bits} bits, too short to keep the message private: ask them for a new certificate, or turn Encrypt off to send it unencrypted.",
                    who = who,
                    bits = bits
                )
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether everyone in the message being written can receive it encrypted, and if not who can't:
/// in the colour of what it means now (red while Encrypt is on: it won't go).
fn encryption_line(ui: &mut Ui, t: &Tokens, r: &quatrelle_engine::Reach, encrypting: bool) {
    let scheme = crate::rich_edit::scheme_name(r.scheme);
    let (color, text) = if r.everyone() {
        (if encrypting { t.ok } else { t.dim }, tf!("Every recipient can receive it encrypted ({scheme})", scheme = scheme))
    } else {
        let names = without_short(r).join(", ");
        let short = r.short.iter().map(|(who, bits)| tf!("{who} ({bits} bits)", who = who, bits = bits)).collect::<Vec<_>>().join(", ");
        let missing = match () {
            _ if names.is_empty() => None,
            _ if r.scheme == quatrelle_engine::Scheme::Pgp => Some(tf!("It can't be encrypted for {names}: no usable OpenPGP key", names = names)),
            _ => Some(tf!("It can't be encrypted for {names}: no certificate", names = names)),
        };
        let short = (!short.is_empty()).then(|| tf!("It can't be encrypted for {names}: key too short to keep it private", names = short));
        let text = [short, missing].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        (if encrypting { t.danger } else { t.dim }, text)
    };
    let shown = ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        icons::paint(ui.painter(), rect, Icon::Lock, color);
        ui.add(egui::Label::new(RichText::new(text.clone()).color(color).small()).truncate());
    });
    shown.response.on_hover_text(text);
}
