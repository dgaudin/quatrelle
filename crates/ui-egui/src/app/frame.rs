// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The window, frame by frame: what comes in, the panes, the windows, what was asked.

use crate::*;

use super::chrome::RIBBON_H;
use super::chrome::caption::{self, TOP_BAR_H, TOP_BAR_MARGIN};

mod guard;
pub(crate) use guard::FrameGuard;
pub use guard::FramePart;
pub(crate) use guard::{Caught, guarded_window};
#[cfg(test)]
pub(crate) use guard::{PanicAt, panic_if};

/// How far one notch of a mouse wheel scrolls, in points: three rows of a pane (the message
/// list's 26-point row, so 78), as the desktop's lists scroll three lines a notch (#392). egui's
/// own 40 points, about a row and a half, took dozens of notches through a long folder list. A
/// touchpad gives points, not notches, and isn't changed. Windows and Linux only: a Mac's wheel
/// gives its accelerated lines of a few points each, which egui's 40 outruns already, and the
/// browser's page reads its own units.
pub(crate) const WHEEL_NOTCH: f32 = 3.0 * 26.0;

impl MailApp {
    /// Every wake, the window shown or not. eframe runs no `ui` while the window is minimized,
    /// hidden or covered, only this: the workers' news is taken in, new mail and reminders are
    /// told on the desktop, and jobs go out. When all of it lived in `ui`, a minimized Quatrelle
    /// announced nothing (and synced nothing new into view) until it was shown again.
    pub fn logic(&mut self, ctx: &egui::Context) {
        self.ui.logic_ran = true;
        // A notification clicked (issue #273): Quatrelle comes forward, at the message it named,
        // minimized or in the notification area too.
        if let Some(opens) = self.services.notification_clicked() {
            self.bring_forward(ctx);
            if let Some(key) = opens {
                self.run("message.reveal", json!({"key": key.to_id()}));
            }
        }
        #[cfg(test)]
        self.panic_at(PanicAt::Logic);
        // An update ready while the window is minimized or behind others: the system says so
        // (and a close below says what becomes of it).
        self.follow_update(ctx);
        // A close, decided here too: `ui` doesn't run while the window is minimized. In a pass
        // that draws, `ui` then leaves it be (egui gives `logic` alone the last pass's input time).
        self.ui.close_checked = Some(ctx.input(|i| i.time));
        self.decide_close(ctx);
        self.tell_textures(ctx);
        if self.pump() {
            ctx.request_repaint();
        }
        // Teams' pictures decoded become textures, whatever the module.
        self.ui.teams_queue.pictures.made(ctx);
        // The contact form's header picture, made on the pictures lane (a card's may be hostile).
        self.contact_header_photo(ctx);
        // The open message's body, back from the reading lane.
        self.take_body();
        self.take_previews();
        // A send held for names being resolved goes once they are, or says why it can't.
        self.send_when_resolved(ctx);
        // A file dialog answered: what asked (Attach, Save As…) completes.
        self.file_dialog_answers(ctx);
        // The print window answered: printed, cancelled, or the PDF opened in the viewer instead.
        self.print_answers(ctx);
        // Talk's calls ring and its notifications are answered, before the announcements below.
        self.talk_rings(ctx);
        self.announce(ctx);
        // Reminders answered from their notification: as from the window's buttons; clicked:
        // the window comes forward, the Reminders window with it. (Before the due list is
        // worked out again below, so a snooze takes effect in this very frame.)
        for (key, what) in self.services.take_reminder_actions() {
            // Answered already (in the window, or on another notification for it), or its time
            // has passed: its buttons have nothing left to do, and nothing to complain about.
            let due = || self.session.due_reminders(self.session.clock.now).iter().any(|r| r.key == key);
            if matches!(what, ReminderAction::Snooze | ReminderAction::Dismiss) && !due() {
                log::info!("reminder {key}: answered from a notification it no longer had");
                continue;
            }
            match what {
                ReminderAction::Snooze => self.run("reminders.snooze", json!({"key": key, "minutes": 5})),
                ReminderAction::Dismiss => self.run("reminders.dismiss", json!({"key": key})),
                ReminderAction::Open => {
                    self.ui.reminders.closed.remove(&key);
                    self.ui.reminders.selected = Some(key);
                    self.bring_forward(ctx);
                }
            }
            ctx.request_repaint();
        }
        // Calendar reminders: the desktop told of each as it comes, whatever the window shows,
        // with Snooze and Dismiss to answer it from there.
        for r in reminders::refresh(&mut self.ui.reminders, &self.session, false) {
            let start = quatrelle_engine::model::dates::civil(r.start, &self.session.clock);
            let when = if r.all_day { String::new() } else { format!("{:02}:{:02}", start.hour, start.minute) };
            let body = if r.location.is_empty() { when } else { format!("{when} · {}", r.location) };
            let (snooze, dismiss) = (tl!("Snooze 5 minutes").to_string(), tl!("Dismiss").to_string());
            self.services.notify_reminder(&r.key, &r.summary, &body, &snooze, &dismiss);
        }
        // Answered or past: their notifications go, so none is left with buttons that fail.
        for key in std::mem::take(&mut self.ui.reminders.gone) {
            self.services.withdraw_reminder(&key);
        }
        // Minimized or covered, the window draws nothing, so the Reminders window — a window of
        // its own, on top of the others — couldn't open: a frame is asked for while something
        // is due, and once that window is up eframe keeps drawing for it.
        if self.session.prefs.reminders_on_top && reminders::showing(&self.ui.reminders) && ctx.input(|i| i.viewport().visible() == Some(false)) {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::RequestPaintWhileHidden);
        }
        self.send_body_work(ctx);
        self.flush_jobs();
        // Woken by the workers when they have news; this is for the clock (reminders, snoozed
        // mail coming back) when nothing else happens.
        ctx.request_repaint_after(std::time::Duration::from_secs(15));
    }

    /// Where the platform has a quit of its own (macOS: `terminate:`, `quit` returning true), a
    /// close of the main window that nothing held open goes that way instead: call it last in
    /// `logic`. Leaving a Mac by closing the eframe window can crash in AppKit's Touch Bar code
    /// once the window is gone, and `terminate:` ends the process before that runs (craft-libs'
    /// quit crate). Whether it took the close over.
    pub fn quit_instead_of_close(ctx: &egui::Context, quit: impl FnOnce() -> bool) -> bool {
        if ctx.viewport_id() != egui::ViewportId::ROOT || !ctx.input(|i| i.viewport().close_requested()) {
            return false;
        }
        // A question (save what's being written?) holds the window open.
        if ctx.viewport(|v| v.commands.contains(&egui::ViewportCommand::CancelClose)) {
            return false;
        }
        if !quit() {
            return false;
        }
        // The window stays for the quit to close.
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        true
    }

    /// The window's GPU device is gone (a driver reset, after the computer slept): no frame can be
    /// drawn any more, so nobody could answer a question. Every message being written is kept as a
    /// draft the way a close keeps it (`compose.keepAll`: on this computer at once, and in Drafts
    /// on the server at the next connection; a draft saved to the server now would go with a
    /// thread the close stops), and Quatrelle closes without asking. Once only, however often
    /// it's said.
    pub fn graphics_lost(&mut self, ctx: &egui::Context) {
        if self.ui.graphics_lost {
            return;
        }
        self.ui.graphics_lost = true;
        log::error!("graphics: the window can't be drawn any more; keeping what's being written as drafts and closing");
        match self.keep_written_now() {
            Ok(kept) => log::info!("graphics: {kept} message(s) being written kept as drafts"),
            Err(e) => log::error!("graphics: the messages being written couldn't be kept as drafts: {e}"),
        }
        self.ui.dialog = None;
        self.ui.closing_anyway = true;
        self.ui.close_now = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Every message being written kept as a draft the way a close keeps it (`compose.keepAll`),
    /// and its jobs handed over now: a draft kept is written to the disk as the job is taken. How
    /// many were kept.
    fn keep_written_now(&mut self) -> Result<u64, String> {
        let kept = self.session.run("compose.keepAll", &json!({})).map(|v| v["kept"].as_u64().unwrap_or(0));
        self.flush_jobs();
        kept.map_err(|e| e.to_string())
    }

    /// Closing with messages being written, online-only accounts' unsent mail or changes held in
    /// memory, or an update waiting: ask first. Decided in [`MailApp::logic`], which eframe runs
    /// with the window minimized too, and closes the window after unless it cancels (craft-libs'
    /// quit crate found this: a close from the taskbar lost the messages being written).
    fn decide_close(&mut self, ctx: &egui::Context) {
        self.forget_cancelled_close();
        // Closed while Compact Now had a data file to itself: done now, it closes (as any close,
        // with its questions).
        if self.ui.close_after_compact && self.session.compacting_in_place().is_none() {
            self.ui.close_after_compact = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // Closing with online-only accounts' unsent mail or changes held in memory: ask first.
        if self.ui.close_now {
            self.ui.close_now = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if ctx.input(|i| i.viewport().close_requested()) && self.session.compacting_in_place().is_some() {
            // Compact Now has the data file to itself, and redb's compaction can't be stopped part
            // way without the whole file gone through at the next start (72 s for a 45 GB one): the
            // window closes once it's done, which its veil says.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ui.close_after_compact = true;
        } else if ctx.input(|i| i.viewport().close_requested()) && self.keeps_running() {
            // The window goes, Quatrelle stays: its icon in the notification area brings it back.
            // Nothing is lost, so nothing is asked.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.ui.put_away = true;
        } else if ctx.input(|i| i.viewport().close_requested()) {
            // Messages being written: kept as drafts if wanted, as Outlook asks; never lost.
            let written = self.session.all_composes().filter(|c| self.session.written(c) && !c.sending).count();
            let (unsent, changes) = self.session.lost_on_close();
            // Messages still on their way: not in the Outbox yet, so closing now would lose them.
            let sending = self.session.still_sending();
            let asked = if self.ui.closing_anyway {
                false
            } else if written > 0 {
                self.ui.dialog = Some(Dialog::SaveOnClose(written));
                self.ui.dialog_for = None;
                true
            } else if unsent + changes + sending > 0 {
                self.ui.dialog = Some(Dialog::LostOnClose { unsent, changes, sending });
                true
            } else if self.ask_about_update() {
                // An update about to be installed, or still downloading: said first.
                self.ask_update_on_close();
                true
            } else {
                false
            };
            if asked {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.ui.close_asked = true;
                // Closed from the taskbar or the Dock while minimized, or from the icon in the
                // notification area while the window is put away there: it comes back to ask.
                if self.ui.put_away || ctx.input(|i| i.viewport().minimized == Some(true)) {
                    self.bring_forward(ctx);
                }
            } else if self.ui.restart_wanted {
                // Restart now, and nothing stopped the close: the new version opens once installed.
                self.services.restart_to_update();
            }
        }
    }

    /// Whether a close of the main window only puts it away, Quatrelle running on: the icon in the
    /// notification area is there to bring it back, and the close isn't a quit. An update ready
    /// is installed as Quatrelle closes, so then the close asks about it as it always did.
    fn keeps_running(&self) -> bool {
        self.session.prefs.keep_running && !self.ui.quitting && !self.ui.closing_anyway && !self.update_bar_wanted() && self.services.tray_shown()
    }

    /// The pictures the window keeps on the graphics card (the glyphs, mail pictures, icons), in
    /// the log every ten minutes, beside the memory the app logs.
    fn tell_textures(&mut self, ctx: &egui::Context) {
        let now = self.session.clock.now;
        // The first a minute after the start, once the window has drawn what it shows.
        if self.ui.textures_told == 0 {
            self.ui.textures_told = now.saturating_sub(540);
        }
        if now.saturating_sub(self.ui.textures_told) < 600 {
            return;
        }
        self.ui.textures_told = now;
        let tm = ctx.tex_manager();
        let tm = tm.read();
        let (mut count, mut bytes, mut biggest) = (0usize, 0usize, (0usize, [0usize; 2]));
        for (_, meta) in tm.allocated() {
            count += 1;
            bytes = bytes.saturating_add(meta.bytes_used());
            if meta.bytes_used() > biggest.0 {
                biggest = (meta.bytes_used(), meta.size);
            }
        }
        log::info!("memory: {count} pictures on the graphics card, {} MB (the biggest {}×{})", bytes >> 20, biggest.1[0], biggest.1[1]);
    }

    /// The address book (recipient suggestions, Select Names, the Focused Inbox), built the way
    /// the search index is: a slice per frame, the window drawing between slices. Asked for
    /// while a message is being written, ahead of the first name typed; kept going once started.
    /// Built whole at that first name, it read every folder of a big mailbox from disk at once
    /// and froze the window for seconds.
    /// Then the sender check, gathered again when what it's made of changed (the book just read,
    /// a contact saved, an account added): the list's marks and the open message's warning follow.
    fn build_contacts(&mut self, ctx: &egui::Context) {
        // The list's marks without any message opened: a first start's book begins its reading
        // (nothing read now; the slices below read it).
        self.session.want_senders();
        let reading = self.session.contacts_pending();
        if (self.session.all_composes().next().is_some() || reading) && !self.session.contacts_step(CONTACTS_BUDGET) {
            ctx.request_repaint();
        }
        // Cheap when nothing changed; never while the book is being read, and never loads it.
        self.session.keep_senders_quietly();
        // The scam check's verdicts are read, for the list's marks and the banner.
        self.session.scam_warm();
        // The book done in this frame, after it drew: the next one shows what the check found.
        if reading && !self.session.contacts_pending() {
            ctx.request_repaint();
        }
    }

    /// The pictures (and the video thumbnails) this frame drew ask for their work (on the
    /// pictures lane where there is one), and what's done of it becomes textures (from upstream
    /// 321bef2, fe86139 and 51d1cd0).
    fn pictures_drawn(&mut self, ctx: &egui::Context) {
        let open = self.session.reading.as_ref().map(|r| (&r.key, r.parsed.as_ref().map_or(&[][..], |p| &p.attachments[..])));
        // A message not kept here (read on the server): its pictures from the source held with it.
        let session = &self.session;
        // An email attached (previewed, or in a window of its own): its own source.
        let attached = &self.ui.attached_sources;
        let held = |k: &MessageKey| session.held_raw(k).or_else(|| attached.get(k).cloned());
        self.ui.pictures.end_frame(ctx, session.store.as_ref(), open, &held, &self.ui.fonts, &mut *self.services);
        self.ui.videos.end_frame(ctx, &mut *self.services);
    }

    /// The whole window.
    pub fn ui(&mut self, ui: &mut Ui) {
        // The clipboard's HTML is read once a paste: again for the next, unless the text of the
        // last is still to go in (a picture alone that couldn't be read).
        if !self.ui.editor.as_ref().is_some_and(|e| e.pastes.unpasted.is_some()) {
            rich_edit::forget_clipboard_html();
        }
        // The switch in Options, wherever it was changed from (a command, another window).
        spellcheck::set_on(self.session.prefs.spell_check);
        let ctx = ui.ctx().clone();
        // Windows of their own drawn apart, or inside this one (the browser): known from the first.
        self.ui.own_windows = !ctx.embed_viewports();
        // Typefaces a message being written asked for (Arial, Calibri…), from the system.
        for name in std::mem::take(&mut self.ui.load_typefaces) {
            crate::look::typefaces::load(&ctx, &mut *self.services, &name);
        }
        // The window draws its own title bar: kept borderless, its scroll bars off its edges.
        caption::begin_frame(&ctx, &mut *self.services);
        let mut main = self.ui.places.get("main").copied();
        after_open(ui, main);
        WindowPlace::note(&mut main, ui);
        if let Some(p) = main {
            self.ui.places.insert("main".into(), p);
        }
        if !self.ui.fonts_ready {
            // Fonts take effect from the next frame; drawing now would miss the bold family.
            self.install_fonts(&ctx, None, None);
            ctx.request_repaint();
            return;
        }
        self.apply_language(&ctx);
        motion::set_enabled(&ctx, self.session.prefs.animations);
        // Ctrl+Q is Mark as read, as Outlook's: egui's own Ctrl+Q closed the window too. On a
        // Mac, Cmd+Q quits, as every Mac app does.
        if !cfg!(target_os = "macos") && ctx.options(|o| !o.quit_shortcuts.is_empty()) {
            ctx.options_mut(|o| o.quit_shortcuts.clear());
        }
        if !std::mem::take(&mut self.ui.logic_ran) {
            self.logic(&ctx);
            self.ui.logic_ran = false;
        }
        self.settle_composes(&ctx);
        if self.ui.close_checked != Some(ctx.input(|i| i.time)) {
            self.decide_close(&ctx);
        }
        // A search started by a command or agent shows its query in the box.
        if let Some((q, _)) = &self.session.search
            && self.ui.search_text.is_empty()
            && !ctx.text_edit_focused()
            && self.session.open_search_folder_name().is_none()
        {
            self.ui.search_text = q.clone();
        }
        let system = self.services.system_style();
        let dark = self.ui.dark.or(system.dark).unwrap_or_else(|| ctx.system_theme() == Some(egui::Theme::Dark));
        let tokens = Tokens::for_dark(dark).with_accent(system.accent.filter(|_| self.ui.system_accent));
        if dark != self.ui.tokens.dark || tokens.accent != self.ui.tokens.accent || ctx.global_style().visuals.panel_fill != self.ui.tokens.surface {
            self.ui.tokens = tokens;
            theme::apply(&ctx, &self.ui.tokens);
        }
        // The title bars the system draws follow (the other windows', the main one's when it's
        // chosen). As the system is, the system knows best; except on Linux, where winit knows
        // no system theme and would say dark: the resolved one is said.
        let said = if cfg!(all(unix, not(target_os = "macos"))) { Some(dark) } else { self.ui.dark };
        super::title_bars_in(&ctx, said);
        // The text size (the comment on issue #267), as egui zooms every window: kept with the
        // preferences, its keys Quatrelle's commands rather than egui's own, which kept nothing.
        if ctx.options(|o| o.zoom_with_keyboard) {
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
        }
        // A wheel notch scrolls three rows, as the desktop's lists do (#392); a touchpad gives
        // points, not notches, and a Mac's wheel a few points a line, both left as egui reads them.
        if !cfg!(any(target_os = "macos", target_arch = "wasm32")) && ctx.options(|o| o.input_options.line_scroll_speed < WHEEL_NOTCH) {
            ctx.options_mut(|o| o.input_options.line_scroll_speed = WHEEL_NOTCH);
        }
        let zoom = zoom_for(self.session.prefs.text_size, self.services.text_scale());
        if ctx.zoom_factor() != zoom {
            ctx.set_zoom_factor(zoom);
        }
        self.shortcuts(&ctx);

        // A window whose message the server replaced by a copy follows it first.
        self.windows_follow_replaced();
        let mut acts: Vec<Action> = Vec::new();
        self.messages_onto_windows(&ctx, &mut acts);
        let t = self.ui.tokens;
        if self.ui.page_message.is_none() {
            self.files_dropped_on_window(&ctx, &mut acts);
        }
        if let Some(key) = self.ui.page_message.clone() {
            self.message_page(ui, &key, &mut acts);
            if let Some(mut d) = self.ui.dialog.take() {
                let keep = dialogs::show(&ctx, &mut d, &self.session, &mut self.ui.people, &mut self.ui.pictures, &t, &mut acts);
                if keep && self.ui.dialog.is_none() {
                    self.ui.dialog = Some(d);
                }
            }
            self.toasts(&ctx);
            self.pictures_drawn(&ctx);
            for a in acts {
                self.act(a);
            }
            self.build_contacts(&ctx);
            self.send_body_work(&ctx);
            self.flush_jobs();
            return;
        }
        let top_bar = egui::Panel::top("topbar")
            .exact_size(TOP_BAR_H)
            .frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(TOP_BAR_MARGIN.0, TOP_BAR_MARGIN.1)))
            .show(ui, |ui| {
                self.top_bar(ui, &mut acts);
            });
        self.ui.top_bar_rect = Some(top_bar.response.rect);
        self.ui.ribbon_panel_rect = None;
        self.ui.ribbon_tabs_rect = None;
        egui::Panel::bottom("status").exact_size(26.0).frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(10, 3))).show(
            ui,
            |ui| {
                self.status_bar(ui);
            },
        );
        // The modules down the window's edge, beside the ribbon, as Outlook's (the other edge
        // for right-to-left languages).
        if self.ui.backstage.is_none() && !self.session.accounts.is_empty() {
            let rail = if i18n::current().rtl() { egui::Panel::right("modules") } else { egui::Panel::left("modules") };
            rail.resizable(false)
                .exact_size(48.0)
                .frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(4, 8)).stroke(egui::Stroke::new(1.0, t.border)))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| super::chrome::module_rail(ui, &t, &self.session, &mut acts));
                });
        }
        if self.ui.backstage.is_none() {
            let ribbon = egui::Panel::top("ribbon")
                .frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(8, 4)).stroke(egui::Stroke::new(1.0, t.border)))
                .show(ui, |ui| {
                    // Too wide for the window: its last buttons lose their labels, as few as it
                    // takes (worked out from this frame for the next).
                    // One height on every tab: switching tabs doesn't nudge the window below.
                    ui.set_min_height(RIBBON_H);
                    let id = widgets::ribbon_fit_id();
                    let start =
                        widgets::RibbonFit { active: true, icons_from: self.ui.ribbon_icons_from, right: ui.max_rect().left(), ..Default::default() };
                    ui.ctx().data_mut(|d| d.insert_temp(id, start));
                    // And its groups of large buttons: the last ones drawn compact (small
                    // buttons stacked), as many as it takes, worked out the same way — per
                    // tab, as each has its own groups.
                    let key = format!("{:?}/{:?}", self.session.module, self.ui.tab);
                    let groups = self.ui.ribbon_groups.get(&key).cloned().unwrap_or_default();
                    let gid = widgets::group_fit_id();
                    let room_right = ui.max_rect().right();
                    ui.ctx().data_mut(|d| d.insert_temp(gid, widgets::GroupFit::start(groups.compact_from, groups.folded_from, groups.columns)));
                    self.ribbon(ui, &mut acts);
                    let fit = ui.ctx().data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<widgets::RibbonFit>(id)));
                    let gfit = ui.ctx().data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<widgets::GroupFit>(gid)));
                    self.ui.ribbon_rect = Some(ui.min_rect());
                    let from = fit.fit(room_right);
                    if from != self.ui.ribbon_icons_from.min(fit.count) {
                        self.ui.ribbon_icons_from = from;
                        ui.ctx().request_repaint();
                    }
                    let next = gfit.next(room_right);
                    if !self.ui.ribbon_groups.get(&key).cloned().unwrap_or_default().draws_as(&next, gfit.groups.len()) {
                        ui.ctx().request_repaint();
                    }
                    self.ui.ribbon_groups.insert(key, next);
                });
            self.ui.ribbon_panel_rect = Some(ribbon.response.rect);
            // A newer Quatrelle ready to install (or a copy left from before): a bar of its own.
            if self.update_bar_wanted() {
                egui::Panel::top("update-bar")
                    .frame(egui::Frame::new().fill(t.accent_soft).inner_margin(Margin::symmetric(12, 6)).stroke(egui::Stroke::new(1.0, t.border)))
                    .show(ui, |ui| self.update_bar(ui, &mut acts));
            }
            // Automatic replies being sent (issue #330): a bar while they're on, as Outlook has.
            let replies = self.replies_on();
            if !replies.is_empty() {
                egui::Panel::top("replies-bar")
                    .frame(
                        egui::Frame::new()
                            .fill(t.warn.gamma_multiply(0.12))
                            .inner_margin(Margin::symmetric(12, 6))
                            .stroke(egui::Stroke::new(1.0, t.border)),
                    )
                    .show(ui, |ui| self.replies_bar(ui, replies, &mut acts));
            }
            // A Talk call rings: a bar over whichever module is shown.
            if let Some(ring) = self.session.talk_ringing().cloned() {
                egui::Panel::top("call-bar")
                    .frame(crate::panes::talk::ringing::frame(&t))
                    .show(ui, |ui| crate::panes::talk::ringing::bar(ui, &t, &ring, &mut acts));
            }
            // The passwords of links sent, to send apart.
            if self.passwords_on() {
                egui::Panel::top("passwords-bar")
                    .frame(
                        egui::Frame::new()
                            .fill(t.warn.gamma_multiply(0.12))
                            .inner_margin(Margin::symmetric(12, 6))
                            .stroke(egui::Stroke::new(1.0, t.border)),
                    )
                    .show(ui, |ui| self.passwords_bar(ui, &mut acts));
            }
        }

        // The browsers for meetings, looked for once as the File page opens (whichever way it
        // does: the rail's Options sets its page itself), not at every frame; the chosen one's
        // profiles with them, and again when another is chosen.
        if self.ui.backstage.is_none() {
            self.ui.browsers = None;
            self.ui.meeting_profiles = None;
        } else {
            let browsers = self.ui.browsers.get_or_insert_with(|| self.services.browsers());
            let chosen = crate::meeting_browser(self.session.prefs.meeting_browser.as_deref(), browsers).map(|(_, program)| program.clone());
            if let Some(program) = chosen
                && self.ui.meeting_profiles.as_ref().is_none_or(|(read, _)| *read != program)
            {
                let profiles = self.services.browser_profiles(&program);
                self.ui.meeting_profiles = Some((program, profiles));
            }
        }
        if self.ui.backstage.is_some() {
            backstage::show(&self.session, &mut self.ui, ui, &mut acts);
            self.ui.backstage_typing = ctx.text_edit_focused();
        } else if self.session.accounts.is_empty() {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ui, |ui| {
                widgets::welcome(ui, &t, self.session.jmap_only, &mut acts);
            });
        } else {
            let module = self.session.module;
            // Right-to-left languages mirror the window: folders on the right, then the list,
            // the reading pane on the left.
            let rtl = i18n::current().rtl();
            let start = |id: &'static str| if rtl { egui::Panel::right(id) } else { egui::Panel::left(id) };
            // Minimized: a narrow strip with the way back, as Outlook's (the modules are on the
            // rail beside the ribbon). Between the two, the pane slides (or changes at once, with
            // animations off).
            let mut expanded = !self.session.prefs.folder_pane_minimized;
            let strip =
                start("nav-min").resizable(false).exact_size(32.0).frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(4, 8)));
            let full = start("nav")
                .resizable(true)
                .default_size(if module == Module::Mail { 230.0 } else { 260.0 })
                .size_range(170.0..=380.0)
                .frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(6, 8)));
            egui::Panel::show_switched(ui, &mut expanded, strip, full, |ui, wide| {
                if !wide {
                    ui.vertical_centered(|ui| {
                        let chevron = if rtl { Icon::ChevronLeft } else { Icon::ChevronRight };
                        if widgets::tiny_icon_button(ui, chevron, "Show the folder pane", &t).clicked() {
                            acts.push(Action::Run("view.folderPane", json!({"minimized": false})));
                        }
                    });
                    return;
                }
                // Minimize, as Outlook's ‹ at the top of its folder pane.
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let chevron = if rtl { Icon::ChevronRight } else { Icon::ChevronLeft };
                    if widgets::tiny_icon_button(ui, chevron, "Minimize the folder pane", &t).clicked() {
                        acts.push(Action::Run("view.folderPane", json!({"minimized": true})));
                    }
                });
                match module {
                    Module::Mail => nav::show(&self.session, &t, ui, &mut acts),
                    Module::Calendar => calendar::nav(&self.session, &mut self.ui, ui, &mut acts),
                    Module::People => people::nav(&self.session, &mut self.ui, ui, &mut acts),
                    Module::Notes => notes::nav(&self.session, &mut self.ui, ui, &mut acts),
                    Module::Tasks => tasks::nav(&self.session, &mut self.ui, ui, &mut acts),
                    // The conversations, where the folders are in Mail.
                    Module::Conversations => conversations::list(&self.session, &mut self.ui, ui, &mut acts),
                    // Talk's rooms, in the same place.
                    Module::Talk => crate::panes::talk::list(&self.session, &mut self.ui, ui, &mut acts),
                }
            });
            // Dragged narrower than it goes: minimized, as the button does.
            if expanded == self.session.prefs.folder_pane_minimized {
                acts.push(Action::Run("view.folderPane", json!({"minimized": !expanded})));
            }
            let pane = self.session.prefs.reading_pane;
            let list_frame = egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border));
            // Beside the mail, the month and the coming appointments (Outlook's To-Do bar), on
            // the far side, where the window has room for it.
            let room = if pane == ReadingPane::Right { 1100.0 } else { 800.0 };
            if module == Module::Mail && self.session.prefs.todo_bar().any() && ui.available_width() > room {
                let end = if rtl { egui::Panel::left("todo") } else { egui::Panel::right("todo") };
                end.resizable(true)
                    .default_size(230.0)
                    .size_range(190.0..=320.0)
                    .frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(10, 8)))
                    .show(ui, |ui| calendar::todo_bar(&self.session, &mut self.ui, ui, &mut acts));
            }
            match (module, pane) {
                (Module::Calendar, _) => {
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                        calendar::show(&self.session, &mut self.ui, ui, &mut acts);
                    });
                }
                (Module::People, _) => {
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                        people::show(&self.session, &mut self.ui, ui, &mut acts);
                    });
                }
                (Module::Notes, _) => {
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                        notes::show(&self.session, &mut self.ui, ui, &mut acts);
                    });
                }
                (Module::Tasks, _) => {
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                        tasks::show(&self.session, &mut self.ui, ui, &mut acts);
                    });
                }
                (Module::Conversations, _) => {
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                        conversations::chat(&self.session, &mut self.ui, ui, &mut acts);
                    });
                }
                (Module::Talk, _) => {
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                        crate::panes::talk::chat(&self.session, &mut self.ui, ui, &mut acts);
                    });
                }
                (Module::Mail, pane) => match pane {
                    ReadingPane::Right => {
                        start("list").resizable(true).default_size(390.0).size_range(280.0..=720.0).frame(list_frame).show(ui, |ui| {
                            list::show(&self.session, &mut self.ui, ui, &mut acts);
                        });
                        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                            reading::show(&mut self.session, &mut self.ui, ui, &mut acts);
                        });
                    }
                    ReadingPane::Bottom => {
                        // A name of its own: under "list" it took the size the list beside the
                        // pane had saved, the whole height, and the pane had no room (issue #17).
                        // The pane always keeps some.
                        let most = (ui.available_height() - 160.0).max(140.0);
                        egui::Panel::top("list-above").resizable(true).default_size(300.0).size_range(140.0..=most).frame(list_frame).show(
                            ui,
                            |ui| {
                                list::show(&self.session, &mut self.ui, ui, &mut acts);
                            },
                        );
                        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
                            reading::show(&mut self.session, &mut self.ui, ui, &mut acts);
                        });
                    }
                    ReadingPane::Off => {
                        egui::CentralPanel::default().frame(list_frame).show(ui, |ui| {
                            if self.session.compose.is_some() {
                                reading::show(&mut self.session, &mut self.ui, ui, &mut acts);
                            } else {
                                list::show(&self.session, &mut self.ui, ui, &mut acts);
                            }
                        });
                    }
                },
            }
        }

        self.message_windows(&ctx, &mut acts);
        self.source_windows(&ctx, &mut acts);
        self.attached_windows(&ctx, &mut acts);
        self.compose_windows(&ctx, &mut acts);
        self.event_windows(&ctx, &mut acts);
        self.item_windows(&ctx, &mut acts);
        let mut caught = None;
        notes::windows(&ctx, &self.session, &mut self.ui, &mut caught, &mut acts);
        self.window_drawn(&ctx, caught);
        self.compacting_window(&ctx);

        // The address book reads the session's people: what is known now, listed again as the
        // book fills in (built a slice per frame, below); its rows are contacts fields, made
        // ready (chips from their text, the names settled, suggestions for what's typed).
        if let Some(Dialog::AddressBook(f)) = self.ui.dialog.as_mut() {
            f.refresh(&mut self.session);
        }
        if let Some(Dialog::SelectNames(f)) = self.ui.dialog.as_mut() {
            f.search.refresh(&mut self.session);
            for (name, text) in [("book-to", &f.to), ("book-cc", &f.cc), ("book-bcc", &f.bcc)] {
                let field = quatrelle_engine::FieldId { window: f.compose, name };
                self.ui.people.prepare(&mut self.session, field, Some(&f.account), crate::dialogs::people_field::accepts_of(name), text);
            }
        }
        // Add calendar's and Open another mailbox's field (and the former's address book), alike.
        if let Some(d) = self.ui.dialog.as_mut() {
            crate::dialogs::people_field::places::prepare(&mut self.ui.people, &mut self.session, d);
        }
        // Attach Item's list: the items of the kind and folder chosen, matching the words typed.
        if let Some(Dialog::AttachItem(f)) = self.ui.dialog.as_mut()
            && f.stale
        {
            f.rows = self.session.item_choices(f.kind, &f.account, &f.folder, &f.query);
            f.picked.retain(|id| f.rows.iter().any(|r| r.id == *id));
            f.stale = false;
            ctx.request_repaint();
        }
        // A message window's own dialogs show in that window: the message acted on now's, or the
        // one the dialog was opened for, in a window while another is written in the reading
        // pane (Close all items asks about it from here; answered here too, it would be done to
        // that other one).
        let in_window = self.session.compose.as_ref().is_some_and(|c| !compose_inline(c, &ctx))
            || self.ui.dialog_for.is_some_and(|id| self.session.all_composes().any(|c| c.id == id && !compose_inline(c, &ctx)));
        #[cfg(test)]
        if self.ui.dialog.is_some() {
            self.panic_at(PanicAt::Dialog);
        }
        if let Some(mut d) = self.ui.dialog.take() {
            if in_window && d.for_compose() {
                self.ui.dialog = Some(d);
            } else {
                let keep = dialogs::show(&ctx, &mut d, &self.session, &mut self.ui.people, &mut self.ui.pictures, &t, &mut acts);
                // A signature written in HTML: how it looks, under the dialog.
                if let Dialog::Signature(f) = &d
                    && f.code
                    && !f.html_code.trim().is_empty()
                {
                    let html = quatrelle_engine::mime::layout::clean_html(&f.html_code);
                    let screen = ctx.content_rect();
                    egui::Area::new(egui::Id::unique("signature-preview"))
                        .order(egui::Order::Tooltip)
                        .pivot(egui::Align2::CENTER_BOTTOM)
                        .fixed_pos(egui::pos2(screen.center().x, screen.max.y - 16.0))
                        .show(&ctx, |ui| {
                            egui::Frame::new()
                                .fill(t.surface)
                                .stroke(egui::Stroke::new(1.0, t.border))
                                .corner_radius(8)
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(560.0);
                                    ui.label(RichText::new(tl!("Preview (pictures on the web aren't loaded here)")).color(t.dim).small());
                                    ui.add_space(6.0);
                                    let pictures = self.session.signature_pictures(&f.account);
                                    reading::html_preview(&self.session, &mut self.ui, ui, &html, &pictures);
                                });
                        });
                }
                if keep && self.ui.dialog.is_none() {
                    self.ui.dialog = Some(d);
                }
            }
        }
        // The window's resize edges, over everything, when it has no system frame to resize by;
        // its title bar over a dialog holding the window.
        caption::end_frame(ui, &t, &*self.services);
        self.toasts(&ctx);
        // Cut, Copy, Paste and Select all on a right-click in the window's text boxes, its
        // dialogs' too (each window of its own's pass has it, in `guarded_window`).
        super::keys::text_box_menu(&ctx);
        // Commands AI agents asked to run, waiting for the user (upstream #255).
        self.agents_asking_window(&ctx);
        // Calendar reminders' window (the desktop is told in `logic`).
        let mut caught = None;
        reminders::show(&ctx, &mut self.ui.reminders, &self.session, &t, &mut caught, &mut acts);
        self.window_drawn(&ctx, caught);
        if reminders::showing(&self.ui.reminders) {
            ctx.request_repaint_after(std::time::Duration::from_secs(15));
        }
        // Video thumbnails the cards asked for.
        for (path, frame) in self.ui.video_frames.iter_mut().filter(|(_, f)| **f == VideoFrame::Pending) {
            *frame = self.services.video_frame(path);
        }
        self.pictures_drawn(&ctx);
        // The conversations' list not drawn: no one on it is shown.
        conversations::list_not_drawn(&self.session, &mut self.ui.conversations, &mut acts);

        for a in acts {
            self.act(a);
        }
        // A big mailbox's search index goes on a slice at a time: keep going while there's more,
        // one slice per frame, with the window drawing between them (as Outlook's search does).
        // Carried on as itself: in its own scope, a Search Folder's staying one.
        // Not while Compact Now has a data file to itself: the search waits, and the window with
        // it rather than drawing as fast as it can (the veil over it asks for its frames).
        if self.session.search_pending && self.session.compacting_in_place().is_none() {
            self.run("search.more", json!({"index": SEARCH_INDEX_BUDGET}));
            ctx.request_repaint();
        }
        self.build_contacts(&ctx);
        // The rows drawn without a preview: a few worked out, drawn in the next frame (which
        // asks for the rest).
        let previews = std::mem::take(&mut self.ui.want_previews);
        if !previews.is_empty() && self.session.compacting_in_place().is_none() {
            self.send_preview_work(&ctx, &previews);
        }
        self.send_body_work(&ctx);
        self.flush_jobs();
        // Looking through an account for old mail goes on a few folders a frame.
        if self.session.archive_scanning() {
            ctx.request_repaint();
        }
        // A task's message looked for on its lane opens once it's found.
        if self.session.task_message_looking() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if std::mem::take(&mut self.ui.focus_main) {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
        caption::tell_before_zooming(&ctx, &mut *self.services);
        let busy = self.session.accounts.iter().any(|a| matches!(a.status, SyncStatus::Connecting | SyncStatus::Syncing { .. }));
        ctx.request_repaint_after(std::time::Duration::from_secs(if busy || !self.ui.toasts.is_empty() { 1 } else { 20 }));
        // A message shown waits to be marked read: woken at its time (issue #304), a moment
        // past it (the clock counts whole seconds).
        if let Some(secs) = self.session.read_due_in() {
            ctx.request_repaint_after(std::time::Duration::from_secs(secs).saturating_add(std::time::Duration::from_millis(50)));
        }
    }
}

/// The window's zoom: Quatrelle's own Text size over the system's own text size (#306), within
/// what the window can be laid out at (the system's 3 times and Quatrelle's 2 would be 6).
pub(crate) fn zoom_for(text_size: u16, system: f32) -> f32 {
    (f32::from(text_size) / 100.0 * system).clamp(0.5, 4.0)
}
