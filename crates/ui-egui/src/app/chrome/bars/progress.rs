// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Send / Receive › Show progress: a small window over the main one listing the work going on
//! in each account, as the engine knows it (`work.list`), read again each second, and Cancel all
//! (`work.cancelAll`), which stops only what stops with nothing lost. What it stopped is said
//! in the window until it closes; what it doesn't stop says why, line by line.

use quatrelle_engine::{Cancel, WorkKind, WorkLine};

use crate::*;

/// The window, while it's open.
#[derive(Clone, Debug, Default)]
pub(crate) struct ProgressWindow {
    /// The work as last read, and when (the window's clock, in seconds).
    lines: Vec<WorkLine>,
    read_at: Option<f64>,
    /// What Cancel all stopped since the window opened.
    cancelled: Vec<WorkLine>,
}

/// How a line of work reads.
fn line_text(s: &Session, l: &WorkLine) -> String {
    let n = |v: Option<u64>| v.unwrap_or(0);
    match l.kind {
        WorkKind::Connecting => tl!("Connecting…").to_string(),
        WorkKind::Sync => {
            let name = l.account.as_deref().and_then(|a| s.folder(a, &l.what)).map_or_else(|| l.what.clone(), crate::i18n::folder);
            if name.is_empty() { tl!("Updating…").to_string() } else { tf!("Updating {folder}", folder = name) }
        }
        WorkKind::Outbox => tf!("{n} messages waiting in the Outbox", n = n(l.done)),
        WorkKind::Changes => tf!("{n} changes waiting for the server", n = n(l.done)),
        WorkKind::Download => tf!("Download all: {done} of {total} messages", done = n(l.done), total = n(l.total)),
        WorkKind::ServerSearch => tf!("Searching the servers for “{words}”", words = l.what),
        WorkKind::Import => match l.total {
            Some(total) => tf!("Importing: {done} of {total} messages", done = n(l.done), total = total),
            None => tf!("Importing: {done} messages", done = n(l.done)),
        },
        WorkKind::Compact => tl!("Compacting the data file").to_string(),
        WorkKind::CopyFolder => {
            let name = l.account.as_deref().and_then(|a| s.folder(a, &l.what)).map_or_else(|| l.what.clone(), crate::i18n::folder);
            tf!("Copying {folder}: {done} of {total} messages", folder = name, done = n(l.done), total = n(l.total))
        }
        WorkKind::Transfer { copy } => {
            let name = l.account.as_deref().and_then(|a| s.folder(a, &l.what)).map_or_else(|| l.what.clone(), crate::i18n::folder);
            if copy {
                tf!("Copying to {folder}: {done} of {total} messages", folder = name, done = n(l.done), total = n(l.total))
            } else {
                tf!("Moving to {folder}: {done} of {total} messages", folder = name, done = n(l.done), total = n(l.total))
            }
        }
    }
}

/// Why Cancel all leaves a line, when it does.
fn kept_why(kind: WorkKind) -> Option<&'static str> {
    match kind {
        WorkKind::Outbox => Some(tl!("Never cancelled: mail waiting to be sent goes as soon as it can")),
        WorkKind::Changes => Some(tl!("Never cancelled: your changes reach the server as soon as it answers")),
        WorkKind::Connecting | WorkKind::Sync => Some(tl!("Can't be stopped midway: Work offline closes the connections")),
        WorkKind::Compact => Some(tl!("Can't be stopped midway: the data file is finished first")),
        WorkKind::Download | WorkKind::ServerSearch | WorkKind::Import | WorkKind::CopyFolder | WorkKind::Transfer { .. } => None,
    }
}

/// Who a line is for: an account's address, or every account.
fn whose(s: &Session, account: Option<&str>) -> String {
    match account.and_then(|a| s.account(a)) {
        Some(a) => a.config.email.clone(),
        None => tl!("Every account").to_string(),
    }
}

impl ProgressWindow {
    /// Cancel all is about to run: what it stops is kept, to be said cancelled.
    pub(crate) fn note_cancel(&mut self, s: &Session) {
        self.cancelled.extend(s.work_lines().into_iter().filter(|l| l.kind.cancel().0 == Cancel::Yes));
        self.read_at = None;
    }
}

impl MailApp {
    /// The progress window, drawn while it's open.
    pub(crate) fn progress_window(&mut self, ctx: &egui::Context) {
        let s = &self.session;
        let t = self.ui.tokens;
        let Some(w) = self.ui.progress.as_mut() else { return };
        let now = ctx.input(|i| i.time);
        if w.read_at.is_none_or(|at| now - at >= 1.0 || now < at) {
            w.lines = s.work_lines();
            w.read_at = Some(now);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        let can_cancel = s.registry().get("work.cancelAll").is_some_and(|c| (c.enabled)(s).is_none());
        let (mut open, mut close, mut cancel) = (true, false, false);
        egui::Window::new(tl!("Progress"))
            .id(egui::Id::unique("work-progress"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-24.0, -48.0))
            .show(ctx, |ui| {
                ui.set_width(440.0);
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if w.lines.is_empty() && w.cancelled.is_empty() {
                        ui.label(RichText::new(tl!("Nothing is going on.")).color(t.dim));
                    }
                    // Account by account, as the engine lists them (the work of every account last).
                    let mut heading: Option<Option<&str>> = None;
                    for l in &w.lines {
                        if heading != Some(l.account.as_deref()) {
                            heading = Some(l.account.as_deref());
                            ui.add_space(4.0);
                            ui.label(RichText::new(whose(s, l.account.as_deref())).font(theme::bold(13.0)).color(t.text));
                        }
                        let text = line_text(s, l);
                        ui.label(RichText::new(&text).color(t.text));
                        if let (Some(done), Some(total)) = (l.done, l.total.filter(|n| *n > 0)) {
                            // Counts are made floats for a fraction only: a few million fit exactly.
                            let fraction = (done.min(total) as f32 / total as f32).clamp(0.0, 1.0);
                            let bar = ui.add(egui::ProgressBar::new(fraction).desired_width(300.0).desired_height(5.0).fill(t.accent));
                            bar.widget_info(|| {
                                let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, &text);
                                info.value = Some((f64::from(fraction) * 100.0).floor());
                                info
                            });
                        }
                        if let Some(why) = kept_why(l.kind) {
                            ui.label(RichText::new(why).color(t.dim).small());
                        }
                    }
                    if !w.cancelled.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(tl!("Cancelled")).font(theme::bold(13.0)).color(t.text));
                        for l in &w.cancelled {
                            ui.label(RichText::new(tf!("{work} — cancelled, what was done is kept", work = line_text(s, l))).color(t.dim));
                        }
                    }
                });
                ui.add_space(8.0);
                ui.label(
                    RichText::new(tl!(
                        "Cancel all stops Download all, the search of the servers, imports, folder copies and mail going from one account to another, keeping what's done. It never touches the changes waiting for a server, the Outbox or a draft."
                    ))
                    .color(t.dim)
                    .small(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let r = ui.add_enabled(can_cancel, egui::Button::new(tl!("Cancel all")));
                    let r = if can_cancel { r } else { r.on_disabled_hover_text(tl!("Nothing going on can be stopped")) };
                    cancel = r.clicked();
                    close = ui.button(tl!("Close")).clicked();
                });
            });
        if cancel {
            w.note_cancel(s);
        }
        if !open || close {
            self.ui.progress = None;
        }
        if cancel {
            self.act(Action::Run("work.cancelAll", json!({})));
        }
    }
}
