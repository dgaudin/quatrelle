// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The reading pane (the open message with its conversation and attachments) and the inline
//! compose form that replaces it while a message is being written.

use egui::{Align, Color32, Margin, Rect, RichText, Sense, Ui, Vec2, vec2};
use quatrelle_engine::mime::{self, AttachmentKind};
use quatrelle_engine::model::{MessageKey, addr, dates};
use quatrelle_engine::{InviteProblem, Session, model::EmailAddress};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::rich_edit;
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};

mod assistant;
mod attachments;
mod bodies;
mod body;
pub(crate) mod check_names;
mod compose;
mod find;
mod header;
pub(crate) use header::subject_box_holds;
#[cfg(test)]
pub(crate) use header::subject_edit_id;
mod invite;
#[cfg(test)]
pub(crate) use invite::all_day_label;
use invite::invite_card;
pub(crate) use invite::whole_name;
mod long_text;
mod people;
pub(crate) mod pictures;
mod plain;
mod security;
mod videos;
mod warnings;
pub(crate) use attachments::attached_window;
use attachments::*;
pub(crate) use attachments::{decode, fitted};
#[cfg(test)]
pub(crate) use attachments::{previewed_formatted, previewed_text};
pub(crate) use bodies::Bodies;
use body::*;
pub(crate) use body::{CellHeights, ShownAs, TextSelection};
#[cfg(test)]
pub(crate) use compose::AcrossState;
#[cfg(test)]
pub(crate) use compose::cell_box;
pub use compose::compose_window;
pub(crate) use compose::dragged;
#[cfg(test)]
pub(crate) use compose::picture_alone;
#[cfg(test)]
pub(crate) use compose::send_block_lines;
pub(crate) use compose::send_block_text;
pub(crate) use compose::{Across, ComposeFinds, FindAsk, MergeUi, QuoteEditors, ask_find, merge_words, voting_menu};
#[cfg(test)]
pub(crate) use compose::{FindSaid, find_text_id, find_with_id, subject_id};
pub(crate) use find::Finds;
#[cfg(test)]
pub(crate) use find::{Doc as FindDoc, MOST as FIND_MOST, field_id as find_field_id, fills as find_fills};
pub(crate) use long_text::LongText;
#[cfg(test)]
pub(crate) use long_text::{CHUNK, chunks};
#[cfg(test)]
pub(crate) use pictures::color_image;
use pictures::*;
pub(crate) use pictures::{Got, OPENED_PX, Pictures, Want, decode_bounded, decode_pixels, decode_pixels_bounded, png_of};
pub(crate) use videos::Videos;
pub(crate) use warnings::{external_tag, scam_banner, scam_headline, sender_warning, watch, watch_banner};

/// HTML written by hand (a signature) as a message shows it: its layout, text and links, its
/// pictures from `pictures` (by `cid:`), those on the web only as their place (nothing is
/// loaded). The text above is its plain twin.
pub fn html_preview(s: &Session, st: &mut UiState, ui: &mut Ui, html: &str, pictures: &[mime::InlinePicture]) {
    // In a box of its own, as a message carries it: its floated boxes (a logo, the name) side by
    // side in it.
    let raw = format!("Content-Type: text/html; charset=utf-8\r\n\r\n<div>{html}</div>");
    let Some(p) = mime::parse(raw.as_bytes()) else { return };
    let t = st.tokens;
    let key = MessageKey::default();
    let mut shown: Vec<String> = Vec::new();
    let mut acts: Vec<Action> = Vec::new();
    let width = ui.available_width();
    let faces = crate::look::typefaces::loaded(ui.ctx());
    let mut body = Body {
        s,
        key: &key,
        p: &p,
        allowed: false,
        shown: &mut shown,
        acts: &mut acts,
        faces,
        zoom: 1.0,
        inline: pictures,
        cells: 0,
        find: None,
        hit: None,
        edit: None,
    };
    if p.layout.is_empty() {
        body.lines(st, ui, &p.rich, width, theme::surface_rgb(&t), Align::Min);
    } else {
        body.blocks(st, ui, &p.layout, width, theme::surface_rgb(&t), mime::layout::Align::Left, 0);
    }
}

use compose::*;
pub(crate) use compose::{delay_menu, follow_up_about, follow_up_label, follow_up_menu, parse_local, when_menu};
// The From row of the message being written, where it's drawn (`reading/compose/sender.rs`).
use compose::sender;
use people::*;
use sender::*;

pub fn show(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    // The mailbox-watch banner, at the top of the pane, for the account shown (the open
    // message's, or the selected one's, or the first account's).
    let account = s
        .reading
        .as_ref()
        .map(|r| r.key.account.clone())
        .or_else(|| s.selection.first().map(|k| k.account.clone()))
        .or_else(|| s.accounts.first().map(|a| a.config.id.clone()));
    if let Some(account) = account {
        watch_banner(s, &t, ui, &account, acts);
    }
    if s.compose.as_ref().is_some_and(|c| crate::compose_inline(c, ui.ctx())) {
        compose(s, st, ui, acts, false);
        return;
    }
    if s.reading.is_none() {
        // Several selected: how many, as Outlook's pane says (issue #26).
        let n = s.selection.len();
        if n > 1 {
            empty(ui, &t, &tf!("{n} messages selected", n = n));
        } else {
            empty(ui, &t, if s.list.is_empty() { "" } else { tl!("Select a message to read it") });
        }
        return;
    }
    // A message just opened comes in: fading up from a few pixels below, quickly.
    let key = s.reading.as_ref().map(|r| r.key.to_id()).unwrap_or_default();
    let k = crate::motion::entrance(ui.ctx(), egui::Id::unique(("reading", key)), crate::motion::NORMAL);
    ui.scope(|ui| {
        ui.multiply_opacity(k);
        ui.add_space(6.0 * (1.0 - k));
        message(s, st, ui, acts, false);
    });
}

/// A message in a window of its own. What it asks for applies to that message: the window hands
/// it on as its own ([`Action::InWindow`]), the main window's selection left as it is.
pub fn window(s: &mut Session, st: &mut UiState, ui: &mut Ui, w: quatrelle_engine::Reading, acts: &mut Vec<Action>) {
    // At its own zoom (the main window's put back after).
    let own = s.window_zoom(&w.key);
    let zoom = std::mem::replace(&mut s.prefs.reading_zoom, own);
    let saved = s.reading.replace(w);
    message(s, st, ui, acts, true);
    s.reading = saved;
    s.prefs.reading_zoom = zoom;
}

/// What asking for something that needs the whole message says while only its text is here:
/// that it's coming, or, once that failed, why it isn't (as the engine's refusals say).
pub(crate) fn still_coming(r: &quatrelle_engine::Reading) -> String {
    r.error.clone().unwrap_or_else(|| quatrelle_engine::STILL_COMING.to_string())
}

/// The sender's voting buttons, above the message: a button per choice, which sends that answer
/// at once; once answered, which one (and the buttons stay, to vote again).
fn vote_bar(ui: &mut Ui, t: &Tokens, key: &MessageKey, choices: &[String], voted: &str, sending: Option<&str>, acts: &mut Vec<Action>) {
    egui::Frame::new().fill(t.accent_soft).corner_radius(6).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), ir, Icon::Info, t.accent);
            let text = match sending {
                Some(c) => tf!("Sending your vote: {choice}…", choice = c),
                None if !voted.is_empty() => tf!("You voted: {choice}. Another button sends a new vote.", choice = voted),
                None => tl!("The sender asks for a vote. Choose your answer:").to_string(),
            };
            ui.label(RichText::new(text).color(t.text));
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for c in choices {
                let chosen = c == voted;
                let label = RichText::new(c).color(if chosen { t.on_accent } else { t.text });
                let b = egui::Button::new(label).fill(if chosen { t.accent } else { t.surface }).stroke(egui::Stroke::new(1.0, t.accent));
                if ui.add_enabled(sending.is_none(), b).on_hover_text(tl!("Send this answer to the sender")).clicked() {
                    acts.push(Action::Run("mail.vote", json!({"key": key.to_id(), "choice": c})));
                }
            }
        });
    });
}

fn message(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>, in_window: bool) {
    // Its scroll bars take their own strip, as the other panes' do (never over the text).
    crate::widgets::solid_scroll_bars(ui);
    let t = st.tokens;
    let Some(r) = s.reading.clone() else { return };
    let summary = s.summary(&r.key).cloned();
    // Voting buttons the sender put on it, the answer sent from here, and one on its way.
    let voting = s.voting(&r.key);
    let vote_sending = s.vote_sending.as_ref().filter(|(k, _)| *k == r.key).map(|(_, c)| c.clone());
    // A chip clicked a moment ago: its preview, unless that click became a double-click.
    settle_attachment_click(st, ui);
    // An attachment shown in place of the text (its chip clicked); Escape goes back.
    let viewing = st
        .attachment_view
        .as_ref()
        .filter(|(k, _)| *k == r.key)
        .map(|(_, i)| *i)
        .filter(|i| r.parsed.as_ref().is_some_and(|p| p.attachments.iter().any(|a| a.index == *i)))
        // Its text alone here: no attachment to show yet.
        .filter(|_| !r.text_first);
    if viewing.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        close_attachment_view(st);
    }
    let viewing = viewing.filter(|_| st.attachment_view.is_some());
    // As Outlook's, the header stays put while the message scrolls under it: the subject, who
    // it's from and to, and what can be done with it (scrolling itself when it's long).
    let headed = viewing.is_none() && r.parsed.is_some();
    if let Some(p) = r.parsed.as_ref().filter(|_| headed) {
        let most = (ui.available_height() * 0.45).max(140.0);
        let mut placed = false;
        let formatted = shown_formatted(s, st, &r.key, p);
        egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(most).id_salt(("reading-head", in_window, r.key.to_id())).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin { left: 24, right: 24, top: 18, bottom: 4 }).show(ui, |ui| {
                placed = header::header(s, t, ui, &r, p, &summary, formatted, in_window, acts);
            });
        });
        egui::Frame::new().inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 4 }).show(ui, |ui| {
            header::actions(s, t, ui, &r, p, formatted, in_window, placed, acts);
        });
    }
    // The find bar, at the bottom, while the message's text is shown.
    let locked = r.security.as_ref().is_some_and(security::still_locked);
    let can = viewing.is_none() && st.dialog.is_none() && r.parsed.is_some() && !locked;
    find::keys(st, ui, in_window, &r.key, can);
    let formatted = r.parsed.as_ref().is_some_and(|p| shown_formatted(s, st, &r.key, p));
    // Shown as Markdown: the text it is shown as (made once).
    let markdown = r.parsed.as_ref().and_then(|p| shown_markdown(s, st, &r.key, p));
    let (lit, offset) = match r.parsed.as_ref().filter(|_| can) {
        Some(p) => find::bar(st, ui, in_window, &r.key, p, formatted, markdown.as_ref()),
        None => (None, None),
    };
    let mut hit: Option<Rect> = None;
    let top = ui.cursor().top();
    // Zoomed in, a picture can be wider than the pane: it scrolls sideways (the text still wraps).
    let zoomed = s.prefs.reading_scale() > 1.0;
    let mut area = egui::ScrollArea::new([zoomed, true]).auto_shrink(false).id_salt(("reading", in_window, r.key.to_id(), viewing));
    if let Some(y) = offset {
        area = area.vertical_scroll_offset(y);
    }
    let scrolled = area.show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin { left: 24, right: 24, top: if headed { 8 } else { 18 }, bottom: 24 }).show(ui, |ui| {
            let Some(p) = &r.parsed else {
                if r.error.is_none() && s.body_waiting(&r.key) {
                    bodies::getting_ready(&t, ui, summary.as_ref());
                    return;
                }
                ui.add_space(30.0);
                match &r.error {
                    Some(e) => {
                        ui.horizontal(|ui| {
                            let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                            icons::paint(ui.painter(), ir, Icon::Warning, t.warn);
                            ui.label(RichText::new(tf!("This message couldn't be downloaded: {error}", error = e)).color(t.dim));
                        });
                        if ui.button(tl!("Try again")).clicked() {
                            acts.push(open_again(s, &r.key));
                        }
                    }
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new(tl!("Downloading the message…")).color(t.dim));
                        });
                    }
                }
                return;
            };
            // Previewing an attachment: back to the message, and what can be done with the file.
            if let Some(index) = viewing
                && let Some(a) = p.attachments.iter().find(|a| a.index == index)
            {
                preview_header(&t, ui, a, acts, &mut st.attachment_view);
                if st.attachment_view.is_none() {
                    close_attachment_view(st);
                }
            }
            if viewing.is_none() {
                // Conversation.
                // Not with View › Conversations off.
                if r.thread.len() > 1 && !in_window && s.prefs.conversations {
                    thread_list(s, &t, ui, &r.thread, &r.key, acts);
                    ui.add_space(10.0);
                }

                assistant::panel(s, &t, ui, &r.key, acts);
                if s.is_sent_copy(&r.key) {
                    header::tracking::card(s, &t, ui, &r.key);
                }
                // One's own poll that came back to oneself is still to be answered.
                if let Some((choices, voted)) = voting.as_ref().filter(|_| !s.is_sent_copy(&r.key) || s.sent_to_me(&r.key)) {
                    vote_bar(ui, &t, &r.key, choices, voted, vote_sending.as_deref(), acts);
                    ui.add_space(8.0);
                }
                // In a window too: the answer goes to that window's message.
                invite_card(s, st, ui, &r.key, acts);
            }

            // An encrypted message not decrypted: nothing of it (its smime.p7m) is shown.
            if r.security.as_ref().is_some_and(security::still_locked) {
                return;
            }

            // Attachments.
            // Pictures the formatted message shows in place aren't listed again as files.
            let formatted = shown_formatted(s, st, &r.key, p);
            let shown: Vec<usize> = if formatted { p.images.iter().filter_map(|i| mime::picture_attachment(p, i)).collect() } else { Vec::new() };
            let in_place = |a: &mime::AttachmentInfo| shown.contains(&a.index);
            // An invitation is shown as its card above, not as a file.
            let invitation = st.invite.iter().any(|(k, _, i)| k == &r.key && i.is_some());
            let is_invite_file = |a: &mime::AttachmentInfo| {
                invitation && (a.mime.to_ascii_lowercase().starts_with("text/calendar") || a.name.to_ascii_lowercase().ends_with(".ics"))
            };
            let files: Vec<_> = p
                .attachments
                .iter()
                .filter(|a| (!a.inline || a.kind() == AttachmentKind::Image) && !in_place(a) && !is_invite_file(a))
                .cloned()
                .collect();
            // Its text came first: the files are on their way (said even when none is listed, the
            // pictures shown in place being among them), or couldn't be had.
            let coming = r.text_first && r.error.is_none();
            if let Some(e) = r.error.as_ref().filter(|_| r.text_first) {
                // The error wraps and the button has its own line: a long error can't push it away.
                ui.horizontal_top(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    icons::paint(ui.painter(), ir, Icon::Warning, t.warn);
                    ui.add(
                        egui::Label::new(RichText::new(tf!("The attachments couldn't be downloaded: {error}", error = e)).color(t.dim).small())
                            .wrap(),
                    );
                });
                if ui.button(tl!("Try again")).clicked() {
                    acts.push(open_again(s, &r.key));
                }
                ui.add_space(6.0);
            }
            if !files.is_empty() || coming {
                ui.horizontal(|ui| {
                    if !files.is_empty() {
                        ui.label(
                            RichText::new(if files.len() == 1 { tl!("1 attachment").to_string() } else { tf!("{n} attachments", n = files.len()) })
                                .color(t.dim)
                                .small(),
                        );
                    }
                    if coming {
                        ui.add(egui::Spinner::new().size(11.0));
                        ui.label(RichText::new(tl!("Downloading the attachments…")).color(t.dim).small());
                    } else if !r.text_first && files.len() > 1 && ui.link(RichText::new(tl!("Save all…")).small()).clicked() {
                        acts.push(Action::SaveAll);
                    }
                });
                // Wrapped into rows, scrolling past three, as Outlook's are.
                if !files.is_empty() {
                    widgets::chip_grid(ui, egui::Id::unique(("attachments", r.key.to_id())), files.len(), 240.0, 400.0, CHIP_H, 3, |ui, i, w| {
                        if let Some(a) = files.get(i) {
                            attachment_card(s, st, ui, &r.key, a, w, acts);
                        }
                    });
                }
                ui.add_space(10.0);
            }
            if let Some(index) = viewing
                && let Some(a) = p.attachments.iter().find(|a| a.index == index)
            {
                let sep = ui.available_rect_before_wrap();
                ui.painter().line_segment([sep.left_top(), sep.right_top()], egui::Stroke::new(1.0, t.border));
                ui.add_space(12.0);
                attachment_preview(s, st, ui, &r.key, a, acts);
                return;
            }
            if p.hidden_words > 0 {
                hidden_bar(&t, ui, &r.key, p);
            }
            if p.had_html {
                html_bar(s, &t, ui, &r.key, p, formatted, markdown.is_some(), acts);
            }
            if let Some(u) = &p.unsubscribe {
                unsubscribe_line(&t, ui, u, acts);
                ui.add_space(6.0);
            }
            let sep = ui.available_rect_before_wrap();
            ui.painter().line_segment([sep.left_top(), sep.right_top()], egui::Stroke::new(1.0, t.border));
            ui.add_space(12.0);
            if han_missing(ui, &p.text) {
                st.han_missing = true;
            }
            // The text is selected as one, whatever it's drawn as (`text_selection`, from
            // upstream 0eeb5d6a).
            text_selection::begin(st, ui, ui.scope_id().with(("message-text", r.key.to_id())), in_window);
            if formatted {
                hit = rich_body(s, st, ui, &r.key, p, lit.clone(), acts);
            } else if let Some(md) = &markdown {
                // As Markdown: plain text in the monospace font, laid out by what's in view when long.
                hit = if md.len() > long_text::LONG {
                    long_text::plain(st, ui, &r.key, md, true, lit.as_ref(), acts)
                } else {
                    plain::markdown_body(st, ui, md, lit.as_ref(), acts)
                };
            } else if p.text.len() > long_text::LONG {
                // Laid out by what's in view: whole, a long one took a frame of its own to lay out.
                hit = long_text::plain(st, ui, &r.key, &p.text, false, lit.as_ref(), acts);
            } else if crate::bidi::has_rtl(&p.text) {
                // Right-to-left text, against the right edge where it starts; selected with the
                // pointer as it reads, and right-click copies it as written too.
                let job = egui::text::LayoutJob::simple(p.text.clone(), theme::regular(14.5), t.text, ui.available_width());
                let r = text_selection::rtl_run(st, ui, job);
                rtl_copy_menu(&r, None, &p.text);
            } else {
                hit = plain::plain_body(st, ui, &p.text, lit.as_ref(), acts);
            }
            // Laid out by what's in view, a long text's copy of all of it is its text.
            let shown = markdown.as_deref().unwrap_or(p.text.as_str());
            let long = if formatted { long_text::many_lines(p) } else { shown.len() > long_text::LONG };
            text_selection::finish(st, ui, long.then_some(shown), s, acts);
        });
    });
    if can {
        find::after_body(st, in_window, &r.key, hit, &scrolled);
    }
    // Ctrl+wheel (or a pinch) over the message zooms it, as Outlook's.
    if r.parsed.is_some()
        && viewing.is_none()
        && ui.rect_contains_pointer(scrolled.inner_rect)
        && let Some(percent) = zoom_step(ui.ctx(), s.prefs.reading_zoom)
    {
        // A window's own zoom, or the main window's.
        let params = if in_window { json!({"percent": percent, "key": r.key.to_id()}) } else { json!({"percent": percent}) };
        acts.push(Action::Run("view.zoom", params));
    }
    // The message scrolled under the header: a line between them.
    if headed && scrolled.state.clamped_offset().y > 0.5 {
        let r = scrolled.inner_rect;
        ui.painter().line_segment([egui::pos2(r.left(), top), egui::pos2(r.right(), top)], egui::Stroke::new(1.0, t.border));
    }
}

/// The zoom Ctrl+wheel (or a pinch) asks for this frame, from `percent`: ten percent a step. egui
/// spreads a wheel's notch over a dozen frames, so a step is taken once it has moved enough and
/// the rest of it let go (until it stops, or for 0.3 s): a notch is one step whatever its size, a
/// pinch a step every 0.3 s.
fn zoom_step(ctx: &egui::Context, percent: u16) -> Option<u16> {
    let (delta, now) = ctx.input(|i| (i.zoom_delta(), i.time));
    let frame = ctx.cumulative_frame_nr();
    let id = egui::Id::unique("reading-zoom");
    // The frame last looked at (egui can draw one twice), the movement added up, and when the
    // last step was taken.
    let (seen, pending, stepped) = ctx.data(|d| d.get_temp::<(u64, f32, Option<f64>)>(id)).unwrap_or((u64::MAX, 0.0, None));
    if seen == frame {
        return None;
    }
    let keep = |pending: f32, stepped: Option<f64>| ctx.data_mut(|d| d.insert_temp(id, (frame, pending, stepped)));
    if !delta.is_finite() || delta <= 0.0 || (delta - 1.0).abs() < 1e-4 {
        // Stopped: the next movement starts afresh.
        keep(0.0, None);
        return None;
    }
    if stepped.is_some_and(|t| now - t < 0.3) {
        keep(0.0, stepped);
        return None;
    }
    let pending = pending + delta.ln();
    if pending.abs() < 1.05f32.ln() {
        keep(pending, stepped);
        return None;
    }
    keep(0.0, Some(now));
    let tens = percent.saturating_add(5) / 10;
    let next = if pending > 0.0 { tens.saturating_add(1) } else { tens.saturating_sub(1) }.saturating_mul(10);
    let (low, high) = (*quatrelle_engine::READING_ZOOM.start(), *quatrelle_engine::READING_ZOOM.end());
    Some(next.clamp(low, high)).filter(|n| *n != percent)
}

fn empty(ui: &mut Ui, t: &Tokens, msg: &str) {
    let msg = tl!(msg);
    ui.centered_and_justified(|ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.35);
            let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Read, t.border);
            ui.add_space(8.0);
            ui.label(RichText::new(msg).color(t.faint));
        });
    });
}

/// The message read, asked for again: chosen by itself or by its row, as it was.
fn open_again(s: &Session, key: &MessageKey) -> Action {
    if s.is_chosen_alone() { Action::OpenAlone(key.clone()) } else { Action::Open(key.clone()) }
}

fn thread_list(s: &Session, t: &Tokens, ui: &mut Ui, thread: &[MessageKey], open: &MessageKey, acts: &mut Vec<Action>) {
    egui::Frame::new().fill(t.chrome).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(8).inner_margin(Margin::symmetric(10, 8)).show(
        ui,
        |ui| {
            // Folded to one line (a long conversation's list would push the message down), with
            // the previous and next message at hand; unfolded on a click, and kept so. Set to be
            // always listed (View › Conversation settings), each message opened starts unfolded,
            // a click folding it for that one.
            let always = s.prefs.expand_conversation;
            let id = if always { egui::Id::unique(("conversation-open", open)) } else { egui::Id::unique("conversation-open") };
            let mut unfolded = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(always);
            let at = thread.iter().position(|k| k == open);
            ui.horizontal(|ui| {
                let label = match at {
                    Some(i) => tf!("Message {i} of {n} in this conversation", i = i + 1, n = thread.len()),
                    None => tf!("{n} messages in this conversation", n = thread.len()),
                };
                // Its arrow drawn, as the folder pane's are: many fonts have no triangle.
                let arrow = egui::IdSalt::new("arrow");
                let text = RichText::new(label).color(t.dim).small();
                let drawn = egui::Button::new((egui::Atom::custom(arrow, Vec2::splat(12.0)), text)).frame(false).atom_ui(ui);
                if let Some(at) = drawn.rect(arrow) {
                    icons::paint(ui.painter(), at, if unfolded { Icon::ChevronDown } else { Icon::ChevronRight }, t.dim);
                }
                let r =
                    drawn.response.on_hover_text(tl!(if unfolded { "Hide the conversation's messages" } else { "Show the conversation's messages" }));
                if r.clicked() {
                    unfolded = !unfolded;
                    ui.ctx().data_mut(|d| d.insert_temp(id, unfolded));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let next = at.and_then(|i| thread.get(i + 1));
                    if ui.add_enabled(next.is_some(), egui::Button::new("›").small()).on_hover_text(tl!("Next in the conversation")).clicked()
                        && let Some(k) = next
                    {
                        acts.push(Action::OpenAlone(k.clone()));
                    }
                    let prev = at.and_then(|i| i.checked_sub(1)).and_then(|i| thread.get(i));
                    if ui.add_enabled(prev.is_some(), egui::Button::new("‹").small()).on_hover_text(tl!("Previous in the conversation")).clicked()
                        && let Some(k) = prev
                    {
                        acts.push(Action::OpenAlone(k.clone()));
                    }
                });
            });
            if !unfolded {
                return;
            }
            for k in thread {
                let Some(m) = s.summary(k) else { continue };
                let current = k == open;
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                if current || resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, if current { t.accent_soft } else { t.hover_row });
                }
                let font = if !m.flags.seen { theme::bold(13.0) } else { theme::regular(13.0) };
                let p = ui.painter_at(rect);
                // In another folder than the list's: set in and greyed, its folder's name first.
                let place = s.elsewhere_folder(k).map(|f| crate::panes::list::short_place(crate::i18n::folder(f)));
                let (inset, ink) = if place.is_some() { (22.0, t.dim) } else { (8.0, t.text) };
                // Each cut where the next begins, the preview at the message's time.
                let at = |x: f32, g: &egui::Galley| rect.left_center() + vec2(x, -g.size().y / 2.0);
                let name = widgets::one_line(ui, m.from.display(), font, ink, 164.0 - inset);
                p.galley(at(inset, &name), name, ink);
                let time = crate::i18n::date(&dates::list_time(m.received_at(), &s.clock));
                let time = p.layout_no_wrap(time, theme::regular(12.0), t.dim);
                let end = rect.width() - 8.0 - time.size().x;
                p.galley(at(end, &time), time, t.dim);
                let mut x = 170.0;
                if let Some(place) = &place {
                    let g = widgets::one_line(ui, place, theme::regular(12.0), t.quiet_text(), end - 10.0 - x);
                    let w = g.size().x;
                    p.galley(at(x, &g), g, t.quiet_text());
                    x += w + 10.0;
                }
                resp.widget_info(|| {
                    let from = m.from.display();
                    let said = place.as_ref().map_or_else(|| from.to_string(), |place| format!("{from}, {place}"));
                    egui::WidgetInfo::selected(egui::Role::ListItem, true, current, said)
                });
                // (In a pane too narrow for a few letters of it, none.)
                let room = end - 10.0 - x;
                if room > 24.0 {
                    let preview = widgets::one_line(ui, &widgets::shorten(s.preview_of(m), 200), theme::regular(12.5), t.dim, room);
                    p.galley(at(x, &preview), preview, t.dim);
                }
                if resp.clicked() && !current {
                    acts.push(Action::OpenAlone(k.clone()));
                }
            }
        },
    );
}

/// Whether `text` has Chinese characters (or kana, hangul) that no font installed now can draw:
/// in the browser, which brings only some fonts, the Simplified Chinese one is then fetched. The
/// first few thousand letters are looked at, each distinct character once.
pub(crate) fn han_missing(ui: &Ui, text: &str) -> bool {
    let cjk = |c: char| matches!(u32::from(c), 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF);
    let mut seen: Vec<char> = Vec::new();
    for c in text.chars().take(4000).filter(|c| cjk(*c)) {
        if seen.len() >= 64 {
            break;
        }
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    if seen.is_empty() {
        return false;
    }
    let font = egui::FontId::proportional(14.5);
    ui.fonts_mut(|f| seen.iter().any(|c| !f.has_glyph(&font, *c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list's unsubscribe address opens when it's a web page or a mail address (bare, it's
    /// written to); anything else stays words, never handed to the system.
    #[test]
    fn an_unsubscribe_address_opens_only_as_a_page_or_a_message() {
        assert_eq!(unsubscribe_link(" https://lists.example/u?id=7 ").as_deref(), Some("https://lists.example/u?id=7"));
        assert_eq!(unsubscribe_link("MAILTO:leave@lists.example").as_deref(), Some("MAILTO:leave@lists.example"));
        assert_eq!(unsubscribe_link("leave@lists.example").as_deref(), Some("mailto:leave@lists.example"));
        for words in
            ["javascript:alert(1)", "file:///etc/passwd", "ftp://lists.example/x", "leave", "@lists.example", "a b@lists.example", "x@localhost", ""]
        {
            assert_eq!(unsubscribe_link(words), None, "{words}");
        }
    }
}
