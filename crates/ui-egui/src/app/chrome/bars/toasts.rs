// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The notices in the window's corner. Each of the engine's new notices takes its turn: several
//! that come together are stacked, [`SHOWN_AT_ONCE`] at most, the others following as those go
//! (« and 2 more » says they're there); an ordinary one (no error, nothing critical) takes the
//! place of the ordinary one before it. A critical one (a mailbox that shows signs of compromise,
//! a change of bank details) goes before the others, stays longer, and a less grave one never
//! puts it out of sight. One that says an answer to an invitation was refused offers the words
//! that went with it: copied, or in the answer's dialog again.

use crate::state::Toast;
use crate::*;

/// Notices shown at once.
pub(crate) const SHOWN_AT_ONCE: usize = 3;
/// Notices kept to show, at most: past it, the oldest that isn't critical goes.
const KEPT: usize = 12;

/// How long a notice shows (seconds).
fn shows_for(t: &Toast) -> f64 {
    if t.answer.is_some() {
        60.0
    } else if t.critical {
        15.0
    } else if t.error {
        7.0
    } else {
        3.5
    }
}

impl MailApp {
    /// The engine's notices since the last frame, each queued to show.
    fn queue_notices(&mut self) {
        if self.session.notices.len() < self.ui.seen_notices {
            self.ui.seen_notices = 0;
        }
        let mut new: Vec<Toast> = self
            .session
            .notices
            .get(self.ui.seen_notices..)
            .unwrap_or_default()
            .iter()
            .map(|n| Toast {
                text: crate::i18n::notice(n),
                error: n.error,
                critical: n.critical,
                undo: n.undo,
                answer: n.answer.clone(),
                shown: None,
            })
            .collect();
        self.ui.seen_notices = self.session.notices.len();
        if new.is_empty() {
            return;
        }
        // Undo takes back the newest move: a notice of one before no longer offers it.
        if let Some(last) = new.iter().rposition(|t| t.undo) {
            for t in self.ui.toasts.iter_mut() {
                t.undo = false;
            }
            for (i, t) in new.iter_mut().enumerate() {
                t.undo &= i == last;
            }
        }
        // An ordinary notice (no error, nothing critical) takes the place of the one before it,
        // as one did: the newest says what's done (a stack of « Moved to … » covered the window).
        for t in new {
            if !t.error && !t.critical {
                self.ui.toasts.retain(|x| x.error || x.critical);
            }
            self.ui.toasts.push(t);
        }
        // The critical ones first; each kind in the order it came.
        self.ui.toasts.sort_by_key(|t| !t.critical);
        while self.ui.toasts.len() > KEPT {
            let i = self.ui.toasts.iter().position(|t| !t.critical).unwrap_or(0);
            self.ui.toasts.remove(i);
        }
    }

    pub(crate) fn toasts(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.queue_notices();
        self.ui.toasts.retain(|t| t.shown.is_none_or(|at| now - at <= shows_for(t)));
        // The first ones show from now; those after wait their turn, their time whole.
        for (i, t) in self.ui.toasts.iter_mut().enumerate() {
            if i < SHOWN_AT_ONCE {
                t.shown.get_or_insert(now);
            } else {
                t.shown = None;
            }
        }
        if self.ui.toasts.is_empty() {
            return;
        }
        let t = self.ui.tokens;
        let shown: Vec<Toast> = self.ui.toasts.iter().take(SHOWN_AT_ONCE).cloned().collect();
        let waiting = self.ui.toasts.len().saturating_sub(SHOWN_AT_ONCE);
        let undo_on_offer = !self.session.undo.is_empty();
        let moving = motion::enabled(ctx);
        let (mut animating, mut next) = (false, f64::INFINITY);
        let mut undone = false;
        // The refused answer to give again, once nothing else is being written.
        let (mut again, free) = (None, self.ui.dialog.is_none());
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -36.0))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .show(ctx, |ui| {
                // As wide as the widest notice (a layout aligned right took the window's width, and
                // its clicks).
                ui.vertical(|ui| {
                    for toast in &shown {
                        let at = toast.shown.unwrap_or(now);
                        let ttl = shows_for(toast);
                        // In: settling; out: fading over its last moments.
                        let since = (now - at) as f32;
                        let (enter, leave) = if moving {
                            (
                                motion::decelerate((since / motion::GENTLE).clamp(0.0, 1.0)),
                                1.0 - motion::accelerate(((since - (ttl as f32 - motion::GENTLE)) / motion::GENTLE).clamp(0.0, 1.0)),
                            )
                        } else {
                            (1.0, 1.0)
                        };
                        if enter < 1.0 || leave < 1.0 {
                            animating = true;
                        } else {
                            next = next.min(at + ttl - f64::from(motion::GENTLE));
                        }
                        let (fill, ink) = if toast.critical || toast.error { (t.danger, Color32::WHITE) } else { (t.text, t.surface) };
                        ui.scope(|ui| {
                            ui.multiply_opacity(enter.min(leave));
                            egui::Frame::new()
                                .fill(fill)
                                .corner_radius(8)
                                .inner_margin(Margin::symmetric(14, 10))
                                .shadow(egui::epaint::Shadow { offset: [0, 2], blur: 10, spread: 0, color: Color32::from_black_alpha(60) })
                                .show(ui, |ui| {
                                    ui.set_max_width(420.0);
                                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                        // Already in the interface's language (`i18n::notice`).
                                        let said = ui.label(RichText::new(&toast.text).color(ink));
                                        let id = egui::Id::unique(("notice", &toast.text, at.to_bits()));
                                        crate::a11y::announce(ui, id, said.rect, &toast.text, toast.critical || toast.error);
                                        let link = |ui: &mut Ui, label: &str| {
                                            let r = ui.add(egui::Label::new(RichText::new(label).color(ink).underline()).sense(Sense::click()));
                                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, label));
                                            r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                                        };
                                        // The move it tells of, taken back (Ctrl+Z does the same).
                                        if toast.undo && undo_on_offer && link(ui, tl!("Undo (Ctrl+Z)")) {
                                            undone = true;
                                        }
                                        if let Some(r) = &toast.answer {
                                            ui.horizontal(|ui| {
                                                if link(ui, tl!("Copy your message")) {
                                                    ui.ctx().copy_text(r.note.clone());
                                                }
                                                if free
                                                    && let Some(f) = crate::pim_dialogs::AnswerForm::again(r)
                                                    && link(ui, tl!("Answer again…"))
                                                {
                                                    again = Some(f);
                                                }
                                            });
                                        }
                                    });
                                });
                        });
                        ui.add_space(6.0);
                    }
                    if waiting > 0 {
                        let more = tf!("and {n} more", n = crate::widgets::count_text(waiting as u64));
                        ui.label(RichText::new(more).color(t.dim).small());
                    }
                });
            });
        if animating {
            ctx.request_repaint();
        } else if next.is_finite() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((next - now).max(0.0)));
        }
        if let Some(f) = again {
            self.ui.toasts.retain(|t| t.answer.as_ref().is_none_or(|r| Some(&r.uid) != f.uid.as_ref()));
            self.act(Action::Dialog(Dialog::AnswerNote(Box::new(f))));
        }
        if undone {
            self.ui.toasts.retain(|t| !t.undo);
            self.act(Action::Run("edit.undo", json!({})));
        }
    }
}
