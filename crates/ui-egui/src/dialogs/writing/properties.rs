// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The properties of the message being written, together: its importance and sensitivity, the
//! receipts asked for, where replies go, when it goes and when it expires, and where its copy
//! goes. Nothing changes before OK; what the account's server can't do is said beside it.

use quatrelle_engine::model::{Sensitivity, SentCopy, dates};
use quatrelle_engine::{Compose, MessageOptions};

use super::*;
use crate::reading::parse_local;

/// A day and a time being typed, and whether they count.
#[derive(Clone, Debug)]
pub(crate) struct Moment {
    pub(crate) on: bool,
    pub(crate) day: String,
    pub(crate) time: String,
}

impl Moment {
    /// `at` when it's set, else `suggested`, off.
    fn new(at: Option<i64>, suggested: i64, clock: &dates::Clock) -> Moment {
        let c = dates::civil(at.unwrap_or(suggested), clock);
        Moment { on: at.is_some(), day: format!("{:04}-{:02}-{:02}", c.year, c.month, c.day), time: format!("{:02}:{:02}", c.hour, c.minute) }
    }

    fn at(&self, clock: &dates::Clock) -> Option<i64> {
        let (day, minutes) = parse_local(&self.day, &self.time)?;
        Some(clock.utc(day.saturating_mul(86_400).saturating_add(minutes.saturating_mul(60))))
    }

    /// Off, or a time still to come.
    fn ready(&self, clock: &dates::Clock) -> bool {
        !self.on || self.at(clock).is_some_and(|w| w > clock.now)
    }

    /// The time in Unix seconds, 0 when it's off: as `compose.update` takes it.
    fn seconds(&self, clock: &dates::Clock) -> i64 {
        self.at(clock).filter(|_| self.on).unwrap_or(0)
    }

    fn draw(&mut self, ui: &mut Ui, t: &Tokens, label: &str, clock: &dates::Clock) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.on, label);
            let day = ui.add(egui::TextEdit::singleline(&mut self.day).desired_width(90.0).hint_text(tl!("YYYY-MM-DD")));
            let time = ui.add(egui::TextEdit::singleline(&mut self.time).desired_width(50.0).hint_text("HH:MM"));
            for (field, name) in [(&day, tl!("Day")), (&time, tl!("Time"))] {
                // To a screen reader, which of the two times it's the day or the hour of.
                ui.ctx().accesskit_node_builder(field.id, |n| n.set_label(format!("{label}, {name}")));
            }
            // Typing one is choosing it.
            self.on |= day.changed() || time.changed();
        });
        if !self.ready(clock) {
            ui.label(RichText::new(tl!("Pick a time in the future.")).color(t.danger).small());
        }
    }
}

/// The properties being chosen.
#[derive(Clone, Debug)]
pub struct PropertiesForm {
    pub(crate) account: String,
    pub(crate) importance: i8,
    pub(crate) read_receipt: bool,
    pub(crate) reply_to: String,
    pub(crate) options: MessageOptions,
    pub(crate) later: Moment,
    pub(crate) expires: Moment,
    /// The folder shown beside "in this folder", kept while another choice is made.
    pub(crate) folder: String,
}

impl PropertiesForm {
    pub fn new(c: &Compose, clock: &dates::Clock) -> PropertiesForm {
        let today = dates::today(clock);
        let day = |n: i64, minutes: i64| clock.utc(today.saturating_add(n).saturating_mul(86_400).saturating_add(minutes * 60));
        PropertiesForm {
            account: c.account.clone(),
            importance: c.importance,
            read_receipt: c.read_receipt,
            reply_to: c.reply_to.clone(),
            options: c.options.clone(),
            later: Moment::new(c.send_after, day(1, 8 * 60), clock),
            expires: Moment::new(Some(c.options.expires).filter(|t| *t != 0), day(7, 17 * 60), clock),
            folder: c.options.send.copy.folder().unwrap_or_default().to_string(),
        }
    }

    /// What's wrong with where replies go, if anything.
    fn reply_problem(&self) -> bool {
        !self.reply_to.trim().is_empty() && quatrelle_engine::model::addr::parse_list(&self.reply_to).is_err()
    }

    fn ready(&self, clock: &dates::Clock) -> bool {
        let folder = self.options.send.copy.folder().is_none_or(|f| !f.is_empty());
        self.later.ready(clock) && self.expires.ready(clock) && !self.reply_problem() && folder
    }

    /// What OK asks of the message.
    fn params(&self, clock: &dates::Clock) -> serde_json::Value {
        let copy = match &self.options.send.copy {
            SentCopy::Usual => json!("usual"),
            SentCopy::None => json!("none"),
            SentCopy::Folder(path) => json!({"folder": path}),
        };
        json!({
            "importance": match self.importance { i if i > 0 => "high", 0 => "normal", _ => "low" },
            "sensitivity": self.options.sensitivity.code(),
            "readReceipt": self.read_receipt,
            "deliveryReceipt": self.options.send.delivery_receipt,
            "replyTo": self.reply_to.trim(),
            "sendAfter": self.later.seconds(clock),
            "expires": self.expires.seconds(clock),
            "sentCopy": copy,
        })
    }
}

/// A sensitivity's name.
pub(crate) fn sensitivity_name(s: Sensitivity) -> &'static str {
    match s {
        Sensitivity::Normal => crate::i18n::tc("sensitivity", "Normal"),
        Sensitivity::Personal => crate::i18n::tc("sensitivity", "Personal"),
        Sensitivity::Private => crate::i18n::tc("sensitivity", "Private"),
        Sensitivity::Confidential => crate::i18n::tc("sensitivity", "Confidential"),
    }
}

/// The options a message being written has that its form doesn't show, one to a line; none:
/// nothing out of the ordinary.
pub(crate) fn options_said(s: Option<&Session>, c: &Compose, clock: &dates::Clock) -> Vec<String> {
    let mut out = Vec::new();
    let o = &c.options;
    if o.sensitivity != Sensitivity::Normal {
        out.push(tf!("Sensitivity: {what}", what = sensitivity_name(o.sensitivity)));
    }
    if o.expires != 0 {
        out.push(tf!("Expires on {when}", when = crate::i18n::date(&dates::full_time(o.expires, clock))));
    }
    if o.send.delivery_receipt {
        out.push(tl!("Asks for a delivery receipt").to_string());
    }
    match &o.send.copy {
        SentCopy::Usual => {}
        SentCopy::None => out.push(tl!("No copy of it will be kept").to_string()),
        SentCopy::Folder(path) => {
            let name = s.and_then(|s| s.folder(&c.account, path)).map_or_else(|| path.clone(), |f| crate::i18n::folder(f).to_string());
            out.push(tf!("Its copy goes in {folder}", folder = name));
        }
    }
    out
}

fn heading(ui: &mut Ui, t: &Tokens, s: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(s).font(theme::bold(13.0)).color(t.text));
}

fn note(ui: &mut Ui, t: &Tokens, s: &str) {
    ui.add(egui::Label::new(RichText::new(s).color(t.dim).small()).wrap());
}

pub(super) fn draw(ui: &mut Ui, f: &mut PropertiesForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0_f32.min((ui.ctx().content_rect().width() - 60.0).max(220.0)));
    title(ui, t, "Message properties");
    heading(ui, t, tl!("Settings"));
    // Side by side, or one under the other in a narrow window: a list never leaves its label.
    if ui.available_width() < 400.0 {
        ui.horizontal(|ui| importance(ui, f, t));
        ui.horizontal(|ui| sensitivity(ui, f, t));
    } else {
        ui.horizontal(|ui| {
            importance(ui, f, t);
            ui.add_space(12.0);
            sensitivity(ui, f, t);
        });
    }
    if f.options.sensitivity != Sensitivity::Normal {
        note(ui, t, tl!("The recipients are told so; it doesn't encrypt the message or stop them from passing it on."));
    }
    heading(ui, t, tl!("Receipts"));
    ui.checkbox(&mut f.options.send.delivery_receipt, tl!("Ask for a receipt when it's delivered"));
    if s.lacks_receipts(&f.account) {
        ui.add(egui::Label::new(RichText::new(tl!("This account's server doesn't offer delivery receipts.")).color(t.warn).small()).wrap());
    }
    ui.checkbox(&mut f.read_receipt, tl!("Ask for a receipt when it's read"));
    heading(ui, t, tl!("Delivery"));
    let name = ui.label(RichText::new(tl!("Replies to")).color(t.dim));
    ui.add(egui::TextEdit::singleline(&mut f.reply_to).desired_width(f32::INFINITY).char_limit(4000)).labelled_by(name.id);
    if f.reply_problem() {
        ui.label(RichText::new(tl!("Check these addresses.")).color(t.danger).small());
    }
    if s.account(&f.account).is_some_and(|a| !a.is_local()) || f.later.on {
        f.later.draw(ui, t, tl!("Don't send before"), &s.clock);
    }
    f.expires.draw(ui, t, tl!("Expires after"), &s.clock);
    if f.expires.on {
        note(ui, t, tl!("Past that time, mail apps that know of it show it as expired. It isn't deleted."));
    }
    heading(ui, t, tl!("Copy of the message sent"));
    match s.copy_refusal(&f.account) {
        Some(why) => note(ui, t, &tf!("In Sent: {why}.", why = crate::i18n::error(why))),
        None => copy_choice(ui, f, s, t),
    }
    let (ok, cancel) = buttons(ui, t, "OK", f.ready(&s.clock));
    if ok {
        acts.push(Action::Run("compose.update", f.params(&s.clock)));
    }
    !(ok || cancel)
}

fn importance(ui: &mut Ui, f: &mut PropertiesForm, t: &Tokens) {
    let shown = |i: i8| {
        if i > 0 {
            tl!("High")
        } else if i < 0 {
            tl!("Low")
        } else {
            tl!("Normal")
        }
    };
    let name = ui.label(RichText::new(tl!("Importance")).color(t.dim));
    let combo = egui::ComboBox::from_id_salt("properties-importance").selected_text(shown(f.importance)).show_ui(ui, |ui| {
        for i in [-1, 0, 1] {
            ui.selectable_value(&mut f.importance, i, shown(i));
        }
    });
    combo.response.labelled_by(name.id);
}

fn sensitivity(ui: &mut Ui, f: &mut PropertiesForm, t: &Tokens) {
    let name = ui.label(RichText::new(tl!("Sensitivity")).color(t.dim));
    let combo = egui::ComboBox::from_id_salt("properties-sensitivity").selected_text(sensitivity_name(f.options.sensitivity)).show_ui(ui, |ui| {
        for x in Sensitivity::ALL {
            ui.selectable_value(&mut f.options.sensitivity, x, sensitivity_name(x));
        }
    });
    combo.response.labelled_by(name.id);
}

/// In Sent, nowhere, or in a folder of the account.
fn copy_choice(ui: &mut Ui, f: &mut PropertiesForm, s: &Session, t: &Tokens) {
    let copy = &mut f.options.send.copy;
    if ui.radio(copy.is_usual(), tl!("Keep it in Sent")).clicked() {
        *copy = SentCopy::Usual;
    }
    if ui.radio(*copy == SentCopy::None, tl!("Keep none")).clicked() {
        *copy = SentCopy::None;
    }
    let folders = s.copy_folders(&f.account);
    ui.horizontal_wrapped(|ui| {
        let chosen = copy.folder().is_some();
        let radio = ui.add_enabled(!folders.is_empty(), egui::RadioButton::new(chosen, tl!("Keep it in this folder:")));
        let shown = |path: &str| folders.iter().find(|x| x.path == path).map_or_else(|| path.to_string(), |x| crate::i18n::folder(x).to_string());
        let mut picked = None;
        let combo = egui::ComboBox::from_id_salt("properties-folder").width(200.0).truncate().selected_text(shown(&f.folder)).show_ui(ui, |ui| {
            for x in &folders {
                if ui.selectable_label(f.folder == x.path, crate::i18n::folder(x)).on_hover_text(&x.path).clicked() {
                    picked = Some(x.path.clone());
                }
            }
        });
        combo.response.labelled_by(radio.id);
        if radio.clicked() && f.folder.is_empty() {
            f.folder = folders.first().map(|x| x.path.clone()).unwrap_or_default();
        }
        let now = radio.clicked() || picked.is_some();
        if let Some(path) = picked {
            f.folder = path;
        }
        if now && let Some(folder) = SentCopy::in_folder(&f.folder) {
            *copy = folder;
        }
    });
    if copy.folder().is_some_and(|p| !folders.iter().any(|x| x.path == p)) {
        ui.label(RichText::new(tl!("This account doesn't have that folder any more.")).color(t.danger).small());
    }
    if *copy == SentCopy::None {
        note(ui, t, tl!("Once it's sent, it won't be in any of your folders."));
    }
}

/// The ribbon's way to them, lit while the message has some its form doesn't show.
pub(crate) fn properties_button(ui: &mut Ui, t: &Tokens, c: &Compose, clock: &dates::Clock, acts: &mut Vec<Action>) {
    let set = options_said(None, c, clock);
    let about = if set.is_empty() {
        tl!("Its sensitivity, its receipts, when it goes and expires, and where its copy is kept").to_string()
    } else {
        set.join("\n")
    };
    if widgets::big_toggle(ui, crate::icons::Icon::MailRules, "Properties", t, !set.is_empty()).on_hover_text(about).clicked() {
        acts.push(Action::Dialog(Dialog::Properties(Box::new(PropertiesForm::new(c, clock)))));
    }
}
