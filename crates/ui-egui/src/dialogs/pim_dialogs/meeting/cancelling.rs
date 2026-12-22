// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Deleting a meeting the user organizes, with guests (issue #235): as Outlook, the guests'
//! cancellation is asked about first, with a box for the user's own words, or the meeting is
//! deleted without telling anyone (a cancellation went at once, in English, with nothing to add).

use super::*;

/// The box asking how a meeting the user organizes is cancelled.
#[derive(Clone, Debug)]
pub struct CancelForm {
    pub uid: String,
    pub summary: String,
    /// The occurrence of a series that's deleted alone.
    pub occurrence: Option<i64>,
    /// The user's words to the guests.
    pub message: String,
    /// The meeting's window that asked it (its Delete), whose own command it is; `0` for the
    /// main window's.
    pub window: u64,
    /// The copy deleted (the one clicked, or its window's).
    pub copy: EventCopy,
}

impl CancelForm {
    pub fn new(uid: &str, summary: &str, occurrence: Option<i64>, copy: &EventCopy) -> Box<CancelForm> {
        Box::new(CancelForm { uid: uid.to_string(), summary: summary.to_string(), occurrence, message: String::new(), window: 0, copy: copy.clone() })
    }

    fn params(&self, notify: bool) -> serde_json::Value {
        let mut p = json!({"uid": self.uid, "notify": notify});
        if let Some(at) = self.occurrence {
            p["occurrence"] = json!(at);
        }
        if notify && !self.message.trim().is_empty() {
            p["message"] = json!(self.message.trim());
        }
        self.copy.named(p)
    }

    /// The deletion, `notify`ing the guests or not, as its window's command when a window asked.
    fn delete(&self, notify: bool) -> Action {
        match self.window {
            0 => Action::Submit("event.delete", self.params(notify)),
            w => Action::ForEvent(w, "event.delete", self.params(notify)),
        }
    }
}

/// The box; whether it stays open.
pub fn cancel(ui: &mut Ui, f: &mut CancelForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(440.0);
    if f.occurrence.is_some() {
        crate::dialogs::title(ui, t, "Cancel this occurrence");
    } else {
        crate::dialogs::title(ui, t, "Cancel meeting");
    }
    ui.add(egui::Label::new(RichText::new(f.summary.as_str()).color(t.dim)).truncate());
    ui.add(
        egui::Label::new(RichText::new(tl!("Your guests are sent a cancellation. Add a message to them, if you like.")).color(t.dim).small()).wrap(),
    );
    ui.add_space(6.0);
    let r = ui.add(
        egui::TextEdit::multiline(&mut f.message)
            .hint_text(tl!("Message to your guests"))
            .desired_rows(4)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(8, 6)),
    );
    crate::dialogs::lines(ui, r.id);
    ui.add_space(10.0);
    // The meeting goes, for its guests too: Cancel is the default button (`danger_buttons`).
    crate::dialogs::button_row(ui, |ui| {
        let mut keep = true;
        if ui.button(tl!("Send cancellation")).clicked() {
            acts.push(f.delete(true));
            keep = false;
        }
        if ui.button(tl!("Delete without sending")).clicked() {
            acts.push(f.delete(false));
            keep = false;
        }
        if widgets::primary_button(ui, "Cancel", t, true).clicked() || (keep && crate::dialogs::enter(ui)) {
            keep = false;
        }
        keep
    })
}
