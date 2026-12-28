// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The windows of their own: messages being written, and messages popped out.

#[cfg(test)]
use super::PanicAt;
use super::{Caught, guarded_window};
use crate::dialogs::people_field::{DIALOG_WINDOWS, MEETING_WINDOWS, places};
use crate::*;

mod event_changed;
mod file_page;
mod followed;
mod item_windows;
use followed::message_viewport;
pub(crate) use item_windows::ItemWindow;
#[cfg(test)]
pub(crate) use item_windows::WindowItem;
mod ribbon;
mod talk_meeting;
mod teams_meeting;

impl MailApp {
    /// Make message `id` the one acted on, with its editor (selection, undo) at hand.
    pub(crate) fn use_compose(&mut self, id: u64) -> bool {
        if !self.session.activate_compose(id) {
            return false;
        }
        use_editor(&mut self.ui, id);
        true
    }

    /// Messages dragged from the list over a message being written in a window of its own (issue
    /// #270): the drag says it attaches them, and let go there they're attached and that window
    /// comes forward. Taken before the panes are drawn, so a folder under that window (the main
    /// window's) doesn't take them too.
    pub(crate) fn messages_onto_windows(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        if !reading::dragged::dragging(ctx) {
            return;
        }
        let windows: Vec<(u64, egui::ViewportId)> = self
            .session
            .all_composes()
            .filter(|c| !compose_inline(c, ctx))
            .map(|c| (c.id, egui::ViewportId::from_hash_of(("compose-window", c.id))))
            .collect();
        if windows.is_empty() {
            return;
        }
        let now = reading::dragged::pointer_on_screen(ctx, self.services.pointer_on_screen());
        let at = reading::dragged::last_place(ctx, now);
        let Some((id, viewport)) = at.and_then(|at| reading::dragged::window_under(ctx, &windows, at)) else { return };
        reading::dragged::note_over(ctx);
        if ctx.input(|i| i.pointer.any_released()) {
            let carried = egui::DragAndDrop::take_payload::<crate::panes::list::DragKeys>(ctx).map_or_else(|| json!({}), |p| p.onto(json!({})));
            acts.push(Action::ForCompose(id, Box::new(Action::Run("compose.attachMessages", carried))));
            ctx.send_viewport_cmd_to(viewport, egui::ViewportCommand::Focus);
        }
    }

    /// The message written in the main window, if any, made the one acted on (another's window
    /// may have taken over last frame); editors of messages gone are dropped.
    pub(crate) fn settle_composes(&mut self, ctx: &egui::Context) {
        let live: std::collections::HashSet<u64> = self.session.all_composes().map(|c| c.id).collect();
        self.ui.editors.retain(|id, _| live.contains(id));
        self.ui.across.keep(&live);
        self.ui.compose_shown.retain(|id| live.contains(id));
        self.settle_question(&live);
        // Their contacts fields go with them, as do a meeting window's (numbered apart) and a
        // dialog's (with an OK held for them), and a book's rows with its dialog: Select Names',
        // or a meeting's Select Attendees.
        let meetings = &self.ui.event_windows;
        let dialog = self.ui.dialog.iter().chain(self.ui.window_dialog.iter().map(|(_, d)| d)).flat_map(places::dialog_windows);
        let windows: std::collections::HashSet<u64> =
            live.iter().copied().chain(meetings.iter().map(|(wid, _)| MEETING_WINDOWS | wid)).chain(dialog).collect();
        let mut books: std::collections::HashSet<u64> =
            meetings.iter().filter(|(_, f)| f.attendees_book.is_some()).map(|(wid, _)| MEETING_WINDOWS | wid).collect();
        if let Some(Dialog::SelectNames(f)) = &self.ui.dialog {
            books.insert(f.compose);
        }
        self.ui.people.settle(&mut self.session, &windows, &books);
        let inline = self.session.all_composes().find(|c| compose_inline(c, ctx)).map(|c| c.id);
        if let Some(id) = inline {
            self.use_compose(id);
        }
    }

    /// Opens `d`, a question or a form about the message being written: the one acted on now, whose
    /// it stays whatever is gone to next.
    pub(crate) fn ask_about_message(&mut self, d: Dialog) {
        self.ui.dialog_for = self.session.compose.as_ref().filter(|_| d.for_compose()).map(|c| c.id);
        self.ui.dialog = Some(d);
    }

    /// A question about a message being written is that message's from the moment it's asked: the
    /// one acted on as it opened, when it wasn't told whose. It shows in that one's window alone
    /// (shown in two, an answer in the other was done to the other message), and goes with it.
    fn settle_question(&mut self, live: &std::collections::HashSet<u64>) {
        let asked = self.ui.dialog.as_ref().is_some_and(Dialog::for_compose);
        if self.ui.dialog.is_none() {
            // Answered: whose it was says nothing of the next one.
            self.ui.dialog_for = None;
        } else if self.ui.dialog_for.is_some_and(|id| !live.contains(&id)) {
            self.ui.dialog_for = None;
            if asked {
                self.ui.dialog = None;
            }
        } else if asked && self.ui.dialog_for.is_none() {
            self.ui.dialog_for = self.session.compose.as_ref().map(|c| c.id);
        }
    }

    /// Each message being written in a window of its own (new mail, popped out, or set aside
    /// when another was started), as Outlook keeps every one open. Closing one keeps it in Drafts.
    pub(crate) fn compose_windows(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let before = self.session.compose.as_ref().map(|c| c.id);
        let ids: Vec<u64> = self.session.all_composes().filter(|c| !compose_inline(c, ctx)).map(|c| c.id).collect();
        // A window opening goes a step down and right of those already open.
        let open = ids.len().saturating_sub(1);
        let mut caught = None;
        for id in ids {
            if self.use_compose(id) {
                let mut mine = Vec::new();
                self.compose_window(ctx, open, before, &mut caught, &mut mine);
                acts.extend(mine.into_iter().map(|a| Action::ForCompose(id, Box::new(a))));
            }
        }
        if let Some(id) = before {
            self.use_compose(id);
        }
        self.window_drawn(ctx, caught);
    }

    /// The window of the message acted on now, opening `n` steps down and right of the last
    /// place (as many as are open already). `acted`: the message the main window's keys and
    /// buttons are for, whose a question asked in this frame is. A panic in its drawing is kept in
    /// `caught`: the window stays open, with what was written in it.
    pub(crate) fn compose_window(&mut self, ctx: &egui::Context, n: usize, acted: Option<u64>, caught: &mut Option<Caught>, acts: &mut Vec<Action>) {
        let Some(c) = self.session.compose.as_ref() else { return };
        let mine = c.id;
        let t = self.ui.tokens;
        let subject = if c.subject.trim().is_empty() { tl!("Untitled").to_string() } else { c.subject.trim().to_string() };
        let id = egui::ViewportId::from_hash_of(("compose-window", c.id));
        let zoom = ctx.zoom_factor();
        let mut builder = crate::os_window()
            .with_title(crate::window_title(tf!("{subject} – Message", subject = subject)))
            .with_min_inner_size(at_zoom([520.0, 420.0], zoom));
        // Where the last one was, and its size: at its opening only (see `first_frame`); each
        // further one a step down and right.
        if first_frame(ctx, id) {
            let step = 28.0 * (n % 8) as f32;
            builder = match self.ui.places.get("compose") {
                Some(p) => WindowPlace { x: p.x + step, y: p.y + step, ..*p }.apply(builder, zoom),
                None => builder.with_inner_size(at_zoom([900.0, 720.0], zoom)),
            };
        }
        let (session, st) = (&mut self.session, &mut self.ui);
        let close = ctx.show_viewport_immediate(id, builder, |ui, _| {
            guarded_window(caught, &ui.ctx().clone(), || {
                let mut place = st.places.get("compose").copied();
                after_open(ui, place);
                trace_window(ui, "compose");
                WindowPlace::note(&mut place, ui);
                if let Some(p) = place {
                    st.places.insert("compose".into(), p);
                }
                let mut mine_acts: Vec<Action> = Vec::new();
                let requested = ui.input(|i| i.viewport().close_requested());
                let escaped = egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(t.surface))
                    .show(ui, |ui| reading::compose_window(session, st, ui, &mut mine_acts))
                    .inner;
                reading::dragged::label_in_window(ui.ctx());
                // Esc there closes it as its title bar's close does (upstream #377).
                let mut closing = requested || escaped;
                // Something written: ask first, as Outlook does.
                if closing && session.compose_written() {
                    if requested {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    }
                    st.dialog = Some(Dialog::SaveChanges);
                    st.dialog_for = Some(mine);
                    closing = false;
                }
                // A dialog for a message shows in that message's window only.
                let here = st.dialog_for.or(acted) == Some(mine);
                if let Some(mut d) = st.dialog.take() {
                    if d.for_compose() && here {
                        #[cfg(test)]
                        st.panic_at(PanicAt::ComposeDialog);
                        let keep = dialogs::show(ui.ctx(), &mut d, session, &mut st.people, &mut st.pictures, &t, &mut mine_acts);
                        dialogs::signature_preview(ui.ctx(), &mut d, session, st);
                        if keep && st.dialog.is_none() {
                            st.dialog = Some(d);
                        }
                    } else {
                        st.dialog = Some(d);
                    }
                }
                acts.extend(mine_acts);
                closing
            })
        });
        // Panicked: the window stays open (closing it would drop the message).
        let close = close.unwrap_or(false);
        if close {
            forget_open(ctx, id);
            acts.push(Action::Run("compose.close", json!({"save": false})));
        }
    }

    /// Each appointment or meeting in a window of its own, as Outlook opens them (several at once,
    /// the main window free meanwhile). One opened as a dialog (from the calendar, a reminder,
    /// Reply with Meeting) moves into a window of its own at once.
    /// While a data file is compacted in place (Compact Now's second step), a window over the rest
    /// says so: what reads or writes the account waits for it, so nothing is to be done meanwhile.
    /// Its first step, attachments made smaller, leaves the window free (File › Info shows it).
    pub(crate) fn compacting_window(&mut self, ctx: &egui::Context) {
        let Some(account) = self.session.compacting_in_place().map(str::to_string) else { return };
        let t = self.ui.tokens;
        let closing = self.ui.close_after_compact;
        let email = self.session.account(&account).map_or(account, |a| a.config.email.clone());
        egui::Modal::new(egui::Id::unique("compacting")).frame(crate::dialogs::dialog_frame(&t)).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(22.0).color(t.accent));
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(tl!("Compacting the data file…")).font(theme::bold(15.0)).color(t.text));
                    ui.label(RichText::new(email).color(t.dim));
                });
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new(tl!(
                    "The space freed inside it goes back to the disk. It takes about a minute for 40 GB; Quatrelle carries on once it's done."
                ))
                .color(t.dim),
            );
            if closing {
                ui.add_space(6.0);
                ui.label(RichText::new(tl!("Quatrelle closes once it's done.")).color(t.text));
            }
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    pub(crate) fn event_windows(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        self.webex_answers();
        self.teams_meeting_answers();
        self.talk_answers();
        if matches!(self.ui.dialog, Some(Dialog::Event(_)))
            && let Some(Dialog::Event(mut f)) = self.ui.dialog.take()
        {
            self.ui.event_window_ids = self.ui.event_window_ids.wrapping_add(1);
            f.window = self.ui.event_window_ids;
            // Opened with guests (Reply with Meeting): a meeting, their lines shown.
            f.inviting |= !f.guests.trim().is_empty() || !f.optional.trim().is_empty();
            self.ui.event_windows.push((self.ui.event_window_ids, f));
        }
        let t = self.ui.tokens;
        let mut windows = std::mem::take(&mut self.ui.event_windows);
        let open = windows.len().saturating_sub(1);
        let mut closed: Vec<u64> = Vec::new();
        // A panic in what a window is made ready with or drawn with is kept here, and said at the
        // end; the windows are put back whatever happens (they hold what is being written).
        let mut caught = None;
        for (n, (wid, f)) in windows.iter_mut().enumerate() {
            // Its address book, listed from the session's (which the window only reads), and its
            // contacts fields made ready: its lines, and the address book's rows while it's open.
            let (session, ui) = (&mut self.session, &mut self.ui);
            let prepared = guarded_window(&mut caught, ctx, || {
                #[cfg(test)]
                ui.panic_at(PanicAt::Prepare);
                if let Some(book) = f.attendees_book.as_mut() {
                    book.search.refresh(session);
                }
                pim_dialogs::prepare(f, session, &mut ui.people);
            });
            // Not made ready: left as it is this frame, and open.
            if prepared.is_none() {
                continue;
            }
            let title = if f.summary.trim().is_empty() { tl!("Untitled").to_string() } else { f.summary.trim().to_string() };
            let title = if f.inviting { tf!("{subject} – Meeting", subject = title) } else { tf!("{subject} – Appointment", subject = title) };
            let id = egui::ViewportId::from_hash_of(("event-window", *wid));
            let zoom = ctx.zoom_factor();
            let mut builder = crate::os_window().with_title(crate::window_title(title)).with_min_inner_size(at_zoom([640.0, 480.0], zoom));
            if first_frame(ctx, id) {
                let step = 28.0 * ((n.min(open)) % 8) as f32;
                builder = match self.ui.places.get("event") {
                    Some(p) => WindowPlace { x: p.x + step, y: p.y + step, ..*p }.apply(builder, zoom),
                    None => builder.with_inner_size(at_zoom([920.0, 700.0], zoom)),
                };
            }
            let (session, places, people) = (&self.session, &mut self.ui.places, &mut self.ui.people);
            #[cfg(test)]
            let hook = self.ui.test_panic;
            let wid = *wid;
            let mut mine: Vec<Action> = Vec::new();
            let (keep, close) = ctx
                .show_viewport_immediate(id, builder, |ui, _| {
                    guarded_window(&mut caught, &ui.ctx().clone(), || {
                        #[cfg(test)]
                        super::frame::panic_if(hook, PanicAt::Meeting);
                        let mut place = places.get("event").copied();
                        after_open(ui, place);
                        trace_window(ui, "event");
                        WindowPlace::note(&mut place, ui);
                        if let Some(p) = place {
                            places.insert("event".into(), p);
                        }
                        let mut keep = true;
                        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::symmetric(14, 10))).show(
                            ui,
                            |ui| {
                                keep = pim_dialogs::meeting(ui, f, session, people, &t, &mut mine);
                            },
                        );
                        (keep, ui.input(|i| i.viewport().close_requested()))
                    })
                })
                // Panicked: the window stays open, its meeting kept.
                .unwrap_or((true, false));
            // Its commands go to the engine as its own: done, the window closes.
            for a in mine {
                acts.push(match a {
                    Action::Submit(cmd, p) => Action::ForEvent(wid, cmd, p),
                    // Its cancellation, asked in the main window, is its own command still.
                    Action::Dialog(Dialog::CancelMeeting(mut c)) => {
                        c.window = wid;
                        Action::Dialog(Dialog::CancelMeeting(c))
                    }
                    // So is its answer, its words written there.
                    Action::Dialog(Dialog::AnswerNote(mut f)) => {
                        f.window = wid;
                        Action::Dialog(Dialog::AnswerNote(f))
                    }
                    other => other,
                });
            }
            if !keep || close {
                forget_open(ctx, id);
                closed.push(wid);
                if let Some(p) = pim_dialogs::webex::leaving(f) {
                    acts.push(Action::Run("webex.deleteMeeting", p));
                }
                if let Some(p) = pim_dialogs::teams_meeting::leaving(f) {
                    acts.push(Action::Run("event.teamsMeeting", p));
                }
                if let Some(p) = pim_dialogs::talk::leaving(f) {
                    acts.push(Action::Run("talk.deleteMeeting", p));
                }
            }
        }
        windows.retain(|(w, _)| !closed.contains(w));
        // A window opened meanwhile (from an action of this frame) is kept too.
        windows.append(&mut self.ui.event_windows);
        self.ui.event_windows = windows;
        self.window_drawn(ctx, caught);
    }

    /// Show only one message, as its own window does (`key` from [`MessageKey::to_id`]).
    pub fn show_message_page(&mut self, key: &str) {
        let Some(k) = MessageKey::from_id(key) else { return };
        if self.session.run("message.popOut", &json!({"key": key})).is_ok() {
            self.ui.page_message = Some(k);
        }
    }

    /// A message's own window: its tabs, its ribbon and the message; a reply written here; closed
    /// when done.
    pub(crate) fn message_page(&mut self, ui: &mut Ui, key: &MessageKey, acts: &mut Vec<Action>) {
        let t = self.ui.tokens;
        if self.session.compose.is_some() {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                reading::show(&mut self.session, &mut self.ui, ui, acts);
            });
            return;
        }
        let Some(w) = self.session.windows.iter().find(|w| &w.key == key).cloned() else {
            // Done with: the window goes (a browser may refuse; then this says so).
            self.services.close_page();
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                ui.centered_and_justified(|ui| ui.label(RichText::new(tl!("You can close this window.")).color(t.dim)));
            });
            return;
        };
        let subject =
            w.parsed.as_ref().map(|p| p.subject.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| tl!("(no subject)").to_string());
        let title = crate::window_title(tf!("{subject} – Message", subject = subject));
        if title != self.ui.title_shown {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.ui.title_shown = title;
        }
        // Ctrl+. and Ctrl+, go on to the next message in the list, or back (issue #391).
        step_keys(ui, &self.session, key, acts);
        let mut mine: Vec<Action> = Vec::new();
        message_content(ui, &mut self.session, &mut self.ui, &w, &mut mine);
        acts.extend(mine.into_iter().map(|a| for_window(key, a)));
    }

    /// Messages opened in windows of their own (double-click), each a native window with its tabs
    /// and ribbon, as Outlook's; in the browser, each in a browser window of its own.
    pub(crate) fn message_windows(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        if self.ui.page_message.is_none() {
            for w in self.session.windows.clone() {
                if self.services.open_message_window(&w.key.to_id()) {
                    self.session.close_window(&w.key);
                }
            }
        }
        let mut caught = None;
        // Windows gone on to another message ([`MailApp::step_window`]) keep their window: the map
        // says which window shows which message now.
        let shown: Vec<MessageKey> = self.session.windows.iter().map(|w| w.key.clone()).collect();
        self.ui.window_of.retain(|k, _| shown.iter().any(|s| s.to_id() == *k));
        // A message opened again whose own window went on to another: a window of its own, not
        // that one drawn twice.
        for k in &shown {
            let own = egui::ViewportId::from_hash_of(("message-window", k.to_id()));
            if !self.ui.window_of.contains_key(&k.to_id()) && self.ui.window_of.values().any(|v| *v == own) {
                // As many tries as there can be windows (eight), and more: one is always free.
                let free = (1..=16u32)
                    .map(|n| egui::ViewportId::from_hash_of(("message-window", k.to_id(), n)))
                    .find(|id| !self.ui.window_of.values().any(|v| v == id));
                if let Some(id) = free {
                    self.ui.window_of.insert(k.to_id(), id);
                }
            }
        }
        for w in self.session.windows.clone() {
            let key = w.key.clone();
            let subject =
                w.parsed.as_ref().map(|p| p.subject.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| tl!("(no subject)").to_string());
            let id = message_viewport(&self.ui.window_of, &key);
            let zoom = ctx.zoom_factor();
            let mut builder = crate::os_window()
                .with_title(crate::window_title(tf!("{subject} – Message", subject = subject)))
                .with_min_inner_size(at_zoom([480.0, 360.0], zoom));
            // Where the last one was, and its size: at its opening only (see `first_frame`).
            if first_frame(ctx, id) {
                builder = match self.ui.places.get("message") {
                    Some(p) => p.apply(builder, zoom),
                    None => builder.with_inner_size(at_zoom([940.0, 740.0], zoom)),
                };
            }
            let (session, st) = (&mut self.session, &mut self.ui);
            let close = ctx.show_viewport_immediate(id, builder, |ui, _| {
                guarded_window(&mut caught, &ui.ctx().clone(), || {
                    #[cfg(test)]
                    st.panic_at(PanicAt::ReadMessage);
                    let mut place = st.places.get("message").copied();
                    after_open(ui, place);
                    trace_window(ui, "message");
                    WindowPlace::note(&mut place, ui);
                    if let Some(p) = place {
                        st.places.insert("message".into(), p);
                    }
                    let mut mine: Vec<Action> = Vec::new();
                    // Escape closes the find bar first, while it's shown, and the window's dialog; on
                    // the File page, it goes back to the message, as Outlook's.
                    let printing = st.print_page.as_ref().is_some_and(|p| p.at == crate::panes::print::Place::Message(key.clone()));
                    let filing = file_page::shown(ui.ctx(), &key) || printing;
                    // Escape in the subject being changed leaves the subject as it was, not the window.
                    let typing = crate::reading::subject_box_holds(ui.ctx(), true, &key);
                    let bar =
                        st.find.shown_in_window(ui.ctx(), &key) || st.window_dialog.as_ref().is_some_and(|(k, _)| *k == key) || filing || typing;
                    let closing = ui.input(|i| i.viewport().close_requested() || (i.key_pressed(Key::Escape) && !bar));
                    if filing && st.window_dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)) {
                        file_page::show(ui.ctx(), &key, false);
                        if let Some(p) = st.print_page.as_mut().filter(|_| printing) {
                            p.closing = true;
                        }
                    }
                    // Ctrl+P prints this window's message.
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::P)) {
                        mine.push(Action::Print);
                    }
                    // Ctrl+. and Ctrl+, go on to the next message in the list, or back (issue #391).
                    step_keys(ui, session, &key, &mut mine);
                    // Delete, and Shift+Delete for good, delete this window's message. Only in a
                    // window of its own: drawn inside the main one, its keys are the main window's.
                    if ui.ctx().viewport_id() != egui::ViewportId::ROOT && !ui.ctx().text_edit_focused() {
                        let (delete, for_good) = ui.input_mut(|i| {
                            let cut = super::keys::cut_is_shift_delete(i.modifiers) && i.events.iter().any(|e| matches!(e, egui::Event::Cut));
                            (i.consume_key(egui::Modifiers::NONE, Key::Delete), i.consume_key(egui::Modifiers::SHIFT, Key::Delete) || cut)
                        });
                        if delete || for_good {
                            mine.extend(super::keys::delete_from_window(&key, for_good));
                        }
                        // Ctrl+Z (Cmd+Z) undoes here as in the main window (a subject changed
                        // here, issue #392); in a text box it's the box's.
                        let held = !session.held_sends().is_empty();
                        if (held || !session.undo.is_empty()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Z)) {
                            mine.push(Action::Run(if held { "compose.undoSend" } else { "edit.undo" }, json!({})));
                        }
                        // Reply, Reply all and Forward by their keys, as in the main window.
                        let answer = ui.input_mut(|i| {
                            let shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
                            if i.consume_key(shift, Key::R) {
                                Some("mail.replyAll")
                            } else if i.consume_key(egui::Modifiers::COMMAND, Key::R) {
                                Some("mail.reply")
                            } else if i.consume_key(egui::Modifiers::COMMAND, Key::F) {
                                Some("mail.forward")
                            } else {
                                None
                            }
                        });
                        if let Some(id) = answer {
                            mine.push(Action::Run(id, json!({})));
                        }
                    }
                    message_content(ui, session, st, &w, &mut mine);
                    let leave = mine.iter().any(|a| matches!(a, Action::Run("message.closeWindow", _)));
                    // The File page (Junk Email options…) is the main window's: brought forward.
                    if mine.iter().any(|a| matches!(a, Action::Backstage(_))) {
                        mine.push(Action::FocusMain);
                    }
                    // What it asks for is done to its message, whatever the main window has selected.
                    acts.extend(mine.into_iter().map(|a| for_window(&key, a)));
                    closing && !leave
                })
            });
            // Panicked: the window stays open.
            let close = close.unwrap_or(false);
            if close {
                forget_open(ctx, id);
                acts.push(Action::Run("message.closeWindow", json!({"key": key.to_id()})));
            }
        }
        self.window_drawn(ctx, caught);
        // A window gone takes its dialog and its ribbon's fit with it.
        if self.ui.window_dialog.as_ref().is_some_and(|(k, _)| !self.session.windows.iter().any(|w| w.key == *k)) {
            self.ui.window_dialog = None;
        }
        let open: std::collections::HashSet<String> = self.session.windows.iter().map(|w| ribbon::fit_key(&w.key)).collect();
        self.ui.ribbon_groups.retain(|k, _| !k.starts_with("message-window/") || open.contains(k));
        let keys: Vec<MessageKey> = self.session.windows.iter().map(|w| w.key.clone()).collect();
        file_page::keep(ctx, &keys);
    }

    /// An action from a message's own window, done to its message: that message stands in as the
    /// one selected and read while it runs, the window's dialog as the open one. A dialog it opens
    /// that acts on the message shows in that window; any other in the main window, brought
    /// forward (an appointment's opens in a window of its own).
    pub(crate) fn act_in_window(&mut self, key: MessageKey, a: Action) {
        self.in_window(key, |app, key| match a {
            Action::FindInMessage => app.ui.find.bar(true, key).open(),
            Action::Print => app.print_in_window(key),
            a => app.act(a),
        });
    }

    /// `run` done for the message of its own window `key` (see [`Self::act_in_window`]). An OK it
    /// starts holding for the names of the window's dialog goes on in that window.
    pub(crate) fn in_window(&mut self, key: MessageKey, run: impl FnOnce(&mut Self, &MessageKey)) {
        let Some(scope) = self.session.enter_window_to_act(&key) else {
            // Its window gone (a file dialog's answer coming late): the reading pane's message
            // still takes it when it's the same one.
            if self.session.reading.as_ref().is_some_and(|r| r.key == key) {
                run(self, &key);
            }
            return;
        };
        let theirs = self.ui.window_dialog.take_if(|(k, _)| *k == key).map(|(_, d)| d);
        let main = std::mem::replace(&mut self.ui.dialog, theirs);
        let held = self.ui.people.holding(DIALOG_WINDOWS);
        run(self, &key);
        if !held && self.ui.people.holding(DIALOG_WINDOWS) {
            self.ui.held_in_window = Some(key.clone());
        }
        match std::mem::replace(&mut self.ui.dialog, main) {
            Some(d) if d.for_message_window() => self.ui.window_dialog = Some((key, d)),
            Some(d) => {
                self.ui.focus_main |= !matches!(d, Dialog::Event(_));
                self.ui.dialog = Some(d);
            }
            None => {}
        }
        self.session.leave_window(scope);
    }
}

/// What a message's own window asks for: done to its message ([`Action::InWindow`]), but what
/// goes to the main window as it is (another message opened, a search, the File page, a link).
fn for_window(key: &MessageKey, a: Action) -> Action {
    let main = match &a {
        Action::Run(id, _) => *id == "message.closeWindow" || ["list.", "search.", "folder.", "view."].iter().any(|p| id.starts_with(p)),
        Action::Open(_)
        | Action::OpenAlone(_)
        | Action::Search(_)
        | Action::Backstage(_)
        | Action::FocusMain
        | Action::Refuse(_)
        | Action::InWindow(..)
        | Action::OpenUrl(_)
        | Action::OpenMeeting(_)
        | Action::SetDark(_)
        | Action::ShowFormatted(..)
        | Action::ShowMarkdown(..) => true,
        _ => false,
    };
    if main { a } else { Action::InWindow(key.clone(), Box::new(a)) }
}

/// A message window's content, as Outlook's: its tabs and ribbon over the message, or its own File
/// page in their place; and its dialog. All but the message are drawn while its message stands in
/// as the one selected and read, so that what's offered is for it, wherever the main window is.
fn message_content(ui: &mut Ui, session: &mut Session, st: &mut UiState, w: &quatrelle_engine::Reading, mine: &mut Vec<Action>) {
    let t = st.tokens;
    let key = &w.key;
    let scope = session.enter_window(key);
    // Its print page is beside its File page's rail.
    let mut printing = st.print_page.take_if(|p| p.at == crate::panes::print::Place::Message(key.clone()));
    let filing = file_page::shown(ui.ctx(), key) || printing.is_some();
    if filing {
        file_page::page(ui, session, &t, w, printing.as_deref_mut(), mine);
        if printing.is_some() {
            st.print_page = printing;
        }
    } else {
        egui::Panel::top(egui::Id::unique(("message-window-ribbon", key.to_id())))
            .frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(8, 4)).stroke(egui::Stroke::new(1.0, t.border)))
            .show(ui, |ui| ribbon::message_ribbon(ui, session, st, w, mine));
    }
    if let Some((k, mut d)) = st.window_dialog.take() {
        if k == *key {
            let keep = dialogs::show(ui.ctx(), &mut d, session, &mut st.people, &mut st.pictures, &t, mine);
            if keep && st.window_dialog.is_none() {
                st.window_dialog = Some((k, d));
            }
        } else {
            st.window_dialog = Some((k, d));
        }
    }
    if let Some(scope) = scope {
        session.leave_window(scope);
    }
    if !filing {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
            reading::window(session, st, ui, w.clone(), mine);
        });
    }
}

/// Where a window was and how big (in points), and whether it was maximized: its normal place is
/// kept while maximized, so Restore goes back to it, as Outlook does.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub maximized: bool,
    /// The size of the monitor it was on, so a window whose monitor went (an external one
    /// unplugged) is brought back on screen ([`WindowPlace::rescue`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<[f32; 2]>,
}

/// Room a window leaves on each side of its monitor for the taskbar, the Dock or a desktop panel,
/// which the monitor size (all egui reports) includes.
pub(crate) const SYSTEM_BAR: egui::Vec2 = egui::vec2(48.0, 48.0);

/// The smallest a window is made to fit its monitor (the main window's minimum size).
pub(crate) const FIT_MIN: egui::Vec2 = egui::vec2(760.0, 480.0);

/// Light or dark as chosen in Quatrelle (none: as the system is), for the title bars the system
/// draws on its windows (the other windows', and the main one's when it's chosen): they followed
/// the system alone, a dark bar on a light Quatrelle. Said once a frame by the main window; each
/// window tells the system when it changes.
pub(crate) fn title_bars_in(ctx: &egui::Context, dark: Option<bool>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("title-bars-in"), dark));
}

/// This window's title bar in Quatrelle's light or dark ([`title_bars_in`]).
fn title_bar_follows(ctx: &egui::Context) {
    let Some(dark) = ctx.data(|d| d.get_temp::<Option<bool>>(egui::Id::unique("title-bars-in"))) else { return };
    // Told again over a window's first frames: one that's just opening doesn't take it yet (on
    // X11 it stayed as it opened).
    const TIMES: u8 = 3;
    let told = egui::Id::unique(("title-bar-told", ctx.viewport_id()));
    let times = match ctx.data(|d| d.get_temp::<(Option<bool>, u8)>(told)) {
        Some((was, times)) if was == dark => times,
        _ => 0,
    };
    if times >= TIMES {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(told, (dark, times.saturating_add(1))));
    ctx.request_repaint();
    let theme = match dark {
        Some(true) => egui::SystemTheme::Dark,
        Some(false) => egui::SystemTheme::Light,
        None => egui::SystemTheme::SystemDefault,
    };
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(theme));
}

impl WindowPlace {
    /// Note where a window is now (nothing while it's minimized; while maximized, only that).
    /// Every window comes by here each frame: its title bar is kept in Quatrelle's light or dark.
    ///
    /// On Wayland no window knows where it is (KDE Plasma), so its size is noted without a place,
    /// the last place kept, as the system places it anyway; and maximized, as the first thing
    /// known of it. Neither was noted, and every start opened a small window. Only a window of
    /// the system's own: one drawn inside another (the browser's) would note the whole page.
    pub fn note(place: &mut Option<WindowPlace>, ui: &Ui) {
        title_bar_follows(ui.ctx());
        let v = ui.input(|i| i.viewport().clone());
        if v.minimized == Some(true) {
            return;
        }
        // Kept in the monitor's own points, whatever the text size: the window keeps its size
        // and place on the screen as the text is made larger or smaller.
        let zoom = ui.ctx().zoom_factor();
        let size = ui.input(|i| i.viewport_rect().size());
        let sized = !ui.ctx().embed_viewports() && size.is_finite() && size.x > 0.0 && size.y > 0.0;
        let monitor = v.monitor_size.filter(|m| m.is_finite() && m.x > 0.0 && m.y > 0.0).map(|m| [m.x, m.y]);
        if v.maximized == Some(true) {
            match place.as_mut() {
                Some(p) => p.maximized = true,
                // Never placed: its size as it is, for when it's no longer maximized.
                None if sized => {
                    *place = Some(WindowPlace { w: size.x, h: size.y, maximized: true, monitor, ..WindowPlace::default() }.scaled(zoom));
                }
                None => {}
            }
            return;
        }
        match (v.outer_rect, v.inner_rect) {
            (Some(outer), Some(inner)) => {
                let here = WindowPlace { x: outer.min.x, y: outer.min.y, w: inner.width(), h: inner.height(), maximized: false, monitor };
                *place = Some(here.scaled(zoom));
            }
            _ if sized => {
                let mut here = WindowPlace { w: size.x, h: size.y, maximized: false, monitor, ..WindowPlace::default() }.scaled(zoom);
                if let Some(was) = place.as_ref() {
                    (here.x, here.y) = (was.x, was.y);
                }
                *place = Some(here);
            }
            _ => {}
        }
    }

    /// Where to move a restored window, once its monitor is known (the other Craft apps' fix): a
    /// window whose monitor differs from the one it was saved on (an external monitor unplugged)
    /// may sit where no monitor is any more, so it's centred on the primary one, whose top-left
    /// corner is the origin. A maximized window fills whichever monitor the system picks.
    pub fn rescue(self, info: &egui::ViewportInfo, zoom: f32) -> Option<egui::Pos2> {
        if self.maximized {
            return None;
        }
        // The place was kept in the monitor's own points; egui reports the monitor in the
        // window's points at text size `zoom`.
        let zoom = zoom_or_own(zoom);
        let saved = egui::Vec2::from(self.monitor?) / zoom;
        let now = info.monitor_size.filter(|s| s.is_finite() && s.x > 0.0 && s.y > 0.0)?;
        if (now - saved).length() <= 1.0 {
            return None;
        }
        let free = now - egui::vec2(self.w / zoom, self.h / zoom);
        Some(egui::pos2((free.x / 2.0).max(0.0), (free.y / 2.0).max(0.0)))
    }

    /// Once the monitor is known, a smaller size and a centred position for a window that doesn't
    /// fit on it, frame included: one saved on a bigger screen, or the default size on a laptop,
    /// reached under the taskbar or past the screen's edge (WordCraft found). `restored`: it was
    /// put where a saved place says (perhaps another monitor), so only its size counts; one the
    /// system placed is on the primary monitor, so its position counts too.
    pub fn fit(info: &egui::ViewportInfo, restored: bool, zoom: f32) -> Option<(egui::Pos2, egui::Vec2)> {
        if info.maximized == Some(true) || info.fullscreen == Some(true) || info.minimized == Some(true) {
            return None;
        }
        // The taskbar and the least size are the screen's own, in the window's points at `zoom`.
        let zoom = zoom_or_own(zoom);
        let bar = SYSTEM_BAR / zoom;
        let least = FIT_MIN / zoom;
        let monitor = info.monitor_size.filter(|s| s.is_finite() && s.x > 0.0 && s.y > 0.0)?;
        let inner = info.inner_rect.filter(|r| r.is_finite())?;
        let outer = info.outer_rect.filter(|r| r.is_finite()).unwrap_or(inner);
        let frame = (outer.size() - inner.size()).max(egui::Vec2::ZERO);
        let room = monitor - 2.0 * bar;
        let too_big = outer.width() > room.x || outer.height() > room.y;
        let edge = monitor - bar;
        let past_edge = !restored && (outer.max.x > edge.x || outer.max.y > edge.y);
        if !too_big && !past_edge {
            return None;
        }
        let size = (room - frame).min(inner.size()).max(least);
        let free = monitor - (size + frame);
        Some((egui::pos2((free.x / 2.0).max(0.0), (free.y / 2.0).max(0.0)), size))
    }

    /// A place that's sensible to open at: a real size, and on a screen as far as can be told.
    pub fn usable(self) -> Option<WindowPlace> {
        let fine = |v: f32| v.is_finite();
        (fine(self.x) && fine(self.y) && self.w >= 200.0 && self.h >= 150.0 && self.w < 20_000.0 && self.h < 20_000.0)
            .then_some(self)
            .filter(|p| p.x > -2_000.0 && p.y > -200.0 && p.x < 20_000.0 && p.y < 20_000.0)
    }

    /// This place, kept in the monitor's own points, in the points of text size `zoom` (egui's
    /// zoom factor), which windows are placed and measured in; or back, by `1 / zoom`.
    pub fn at_zoom(self, zoom: f32) -> WindowPlace {
        self.scaled(1.0 / zoom_or_own(zoom))
    }

    fn scaled(self, by: f32) -> WindowPlace {
        let by = zoom_or_own(by);
        WindowPlace {
            x: self.x * by,
            y: self.y * by,
            w: self.w * by,
            h: self.h * by,
            maximized: self.maximized,
            monitor: self.monitor.map(|[w, h]| [w * by, h * by]),
        }
    }

    /// Open a window where this place says, at text size `zoom` (egui's zoom factor; 1 for the
    /// main window, opened before the text size is set).
    pub fn apply(self, b: egui::ViewportBuilder, zoom: f32) -> egui::ViewportBuilder {
        match self.at_zoom(zoom).usable() {
            // On Windows, winit 0.30.13 showed a window created maximized at once, though eframe
            // keeps it hidden until its first frame: it appeared, vanished and appeared again. The
            // patched winit (storytold/winit) maximizes a hidden window only as it's shown.
            Some(p) => b.with_position([p.x, p.y]).with_inner_size([p.w, p.h]).with_maximized(p.maximized),
            None => b,
        }
    }
}

/// What a window does once it has opened, from its place as it opened (`place`), called at the
/// top of each of its frames before the place is noted again: on the first frame that knows its
/// monitor, one restored where no monitor is any more is brought back ([`WindowPlace::rescue`]),
/// and one too big for its screen is made to fit ([`WindowPlace::fit`]).
///
/// [`forget_open`] when it closes, so it does the same when it opens again.
pub fn after_open(ui: &Ui, place: Option<WindowPlace>) {
    let ctx = ui.ctx();
    let id = egui::Id::unique(("after-open", ctx.viewport_id()));
    let place = place.and_then(WindowPlace::usable);
    // Absent: its first frame; Some(pending): still to check once the monitor is known.
    let pending: Option<Option<WindowPlace>> = ctx.data(|d| d.get_temp(id));
    // A window with no place (the system put it) is checked too.
    let pending = pending.unwrap_or_else(|| Some(place.unwrap_or_default()));
    let info = ui.input(|i| i.viewport().clone());
    let known = info.monitor_size.is_some_and(|m| m.is_finite() && m.x > 0.0 && m.y > 0.0);
    let pending = match pending {
        Some(p) if known => {
            let restored = place.is_some();
            let zoom = ctx.zoom_factor();
            // Maximized as it opened, and not now: an X11 window manager (KWin under XWayland)
            // passes over maximizing a window that isn't shown yet, which is how it was asked;
            // asked again now it's shown.
            if p.maximized && info.maximized == Some(false) && !ctx.embed_viewports() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
            if let Some(pos) = p.rescue(&info, zoom) {
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            } else if !p.maximized
                && let Some((pos, size)) = WindowPlace::fit(&info, restored, zoom)
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            }
            None
        }
        other => other,
    };
    ctx.data_mut(|d| d.insert_temp(id, pending));
}

/// A zoom factor to measure by: one that makes no sense is the interface's own.
fn zoom_or_own(zoom: f32) -> f32 {
    if zoom.is_finite() && zoom > 0.0 { zoom } else { 1.0 }
}

/// A window's size in the monitor's own points as egui's points at text size `zoom`: the size a
/// window opens at, and the least it can be, stay as they are on the screen at any text size (at
/// 200 % a message window's least height was taller than a laptop's screen).
pub(crate) fn at_zoom(size: [f32; 2], zoom: f32) -> [f32; 2] {
    let zoom = zoom_or_own(zoom);
    [size[0] / zoom, size[1] / zoom]
}

/// A closed window opens afresh next time ([`after_open`]).
pub(crate) fn forget_open(ctx: &egui::Context, viewport: egui::ViewportId) {
    ctx.data_mut(|d| d.remove::<Option<WindowPlace>>(egui::Id::unique(("after-open", viewport))));
}

impl MailApp {
    /// The window of message `key` goes on `by` messages in the list (issue #391), staying the
    /// same window: where it is, as big, its title the new message's.
    pub(crate) fn step_window(&mut self, key: &MessageKey, by: i64) {
        let id = message_viewport(&self.ui.window_of, key);
        let cmd = if by < 0 { "message.windowPrevious" } else { "message.windowNext" };
        let Ok(answer) = self.session.run(cmd, &json!({"key": key.to_id()})) else { return };
        let Some(to) = answer["key"].as_str().and_then(MessageKey::from_id) else { return };
        self.ui.window_of.remove(&key.to_id());
        self.ui.window_of.insert(to.to_id(), id);
        if self.ui.page_message.as_ref() == Some(key) {
            self.ui.page_message = Some(to);
        }
    }
}

/// Ctrl+. and Ctrl+, in a message's window: the next message in the list, or the one before
/// (issue #391), as Outlook's message window has them. With none there (the list's end, an opened
/// file's window), nothing happens, as its arrow is dimmed.
fn step_keys(ui: &Ui, s: &Session, key: &MessageKey, acts: &mut Vec<Action>) {
    let command = egui::Modifiers::COMMAND;
    let (next, previous) = ui.input_mut(|i| (i.consume_key(command, Key::Period), i.consume_key(command, Key::Comma)));
    let by = if next {
        1
    } else if previous {
        -1
    } else {
        return;
    };
    if s.window_neighbour(key, by).is_some() {
        acts.push(Action::StepWindow(key.clone(), by));
    }
}
