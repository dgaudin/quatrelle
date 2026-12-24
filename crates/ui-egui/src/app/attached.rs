// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages read apart from the folders, each in a window of its own as Outlook opens them (an
//! email attached, at a double-click; a message file opened with Quatrelle): formatted as a
//! message reads, with Reply, Reply all, Forward and Save as. Each opens where the last one was,
//! at its size.

use crate::*;

use super::guarded_window;

/// The room the longest name of sending again, or starting a new message, takes with its icon.
const AGAIN_ROOM: f32 = 300.0;

impl MailApp {
    /// Each message read apart, in a native window (in the browser, a window in the page).
    pub(crate) fn attached_windows(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        if self.session.loose.is_empty() {
            return;
        }
        let t = self.ui.tokens;
        let (session, st) = (&self.session, &mut self.ui);
        // A panic in a window's drawing is kept for the whole pass, and said once it's over.
        let mut caught = None;
        for l in &session.loose {
            let key = json!(l.key.to_id());
            let subject = if l.parsed.subject.trim().is_empty() { tl!("(no subject)").to_string() } else { l.parsed.subject.trim().to_string() };
            let id = egui::ViewportId::from_hash_of(("attached-window", l.key.to_id()));
            let zoom = ctx.zoom_factor();
            let mut builder = crate::os_window()
                .with_title(crate::window_title(tf!("{subject} – Message", subject = subject)))
                .with_min_inner_size(super::windows::at_zoom([480.0, 360.0], zoom));
            // Where the last one was, and its size: at its opening only (see `first_frame`).
            if first_frame(ctx, id) {
                builder = match st.places.get("attached") {
                    Some(p) => p.apply(builder, zoom),
                    None => builder.with_inner_size(super::windows::at_zoom([900.0, 760.0], zoom)),
                };
            }
            let close = ctx.show_viewport_immediate(id, builder, |ui, _| {
                guarded_window(&mut caught, &ui.ctx().clone(), || {
                    let mut place = st.places.get("attached").copied();
                    super::windows::after_open(ui, place);
                    trace_window(ui, "attached");
                    super::windows::WindowPlace::note(&mut place, ui);
                    if let Some(p) = place {
                        st.places.insert("attached".into(), p);
                    }
                    if st.loose_raise.as_ref() == Some(&l.key) {
                        st.loose_raise = None;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    let mut closing = ui.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape));
                    egui::Panel::top(egui::Id::unique(("attached-window-bar", l.key.to_id())))
                        .frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(8, 6)).stroke(egui::Stroke::new(1.0, t.border)))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (cmd, icon, label) in [
                                    ("loose.reply", Icon::Reply, "Reply"),
                                    ("loose.replyAll", Icon::ReplyAll, "Reply all"),
                                    ("loose.forward", Icon::Forward, "Forward"),
                                ] {
                                    if widgets::tool_button(ui, icon, label, &t, true).clicked() {
                                        acts.push(Action::Run(cmd, json!({"key": key})));
                                    }
                                }
                                widgets::group_sep(ui, &t);
                                if widgets::tool_button(ui, Icon::Inbox, "Save as…", &t, true).clicked() {
                                    acts.push(Action::SaveLoose(l.key.clone()));
                                }
                                // Last, its icon alone in a narrow window: it pushes none of the others out.
                                let (icon, label, act) = crate::dialogs::again_item(session, &l.key);
                                let again = if ui.available_width() > AGAIN_ROOM {
                                    widgets::tool_button(ui, icon, label, &t, true)
                                } else {
                                    widgets::bar_icon_button(ui, icon, label, &t)
                                };
                                if again.clicked() {
                                    acts.push(act);
                                }
                                // Drawn inside the page (the browser), the window has no title bar.
                                if ui.ctx().embed_viewports() {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if widgets::tool_button(ui, Icon::Close, "Close", &t, true).clicked() {
                                            closing = true;
                                        }
                                    });
                                }
                            });
                        });
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface).inner_margin(Margin::same(16))).show(ui, |ui| {
                        crate::widgets::solid_scroll_bars(ui);
                        egui::ScrollArea::vertical().auto_shrink(false).id_salt(("attached-window", l.key.to_id())).show(ui, |ui| {
                            crate::reading::attached_window(session, st, ui, l, acts);
                        });
                    });
                    closing
                })
            });
            // Panicked: the window is closed (it holds nothing of its own to keep).
            if close.unwrap_or(true) {
                super::windows::forget_open(ctx, id);
                acts.push(Action::Run("loose.close", json!({"key": key})));
            }
        }
        self.window_drawn(ctx, caught);
    }

    /// A message read apart, opened: its window comes to the front.
    pub(crate) fn raise_loose(&mut self, answer: &Value) {
        self.ui.loose_raise = answer.get("key").and_then(Value::as_str).and_then(quatrelle_engine::model::MessageKey::from_id);
    }
}
