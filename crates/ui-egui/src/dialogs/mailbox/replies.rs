// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The dialog of an account's automatic replies: each day with its time in the local zone, as
//! Outlook's (every server keeps the moments: Exchange and JMAP, and Quatrelle's Sieve script,
//! issue #330); where the server keeps HTML (Exchange, JMAP) each reply is edited formatted, Sieve
//! keeping plain text.

use super::*;
use quatrelle_engine::mime::rich::{PICTURE, Styles};
use quatrelle_engine::model::dates::{self, Clock};
use quatrelle_engine::model::job::{Vacation, clock_string, local_parts, moment};

/// The longest HTML taken in from a server (it may have been set by anyone with access to the
/// mailbox), as the signature's HTML code is.
const MAX_REPLY_HTML: usize = 200_000;

/// A reply being edited formatted: its own text editor.
#[derive(Clone, Debug)]
pub(crate) struct ReplyEdit {
    pub compose: Compose,
    editor: SignatureEditor,
    /// The server's HTML it was read from, and the reply as it was then (its words and HTML):
    /// left as it was, the server's own goes back unchanged, as Outlook keeps it (the editor's
    /// HTML would lose what it can't show: a table, a typeface, a picture).
    server: Option<String>,
    was: (String, String),
}

impl ReplyEdit {
    /// An editor (`id`) holding a reply: from the server's HTML when it has some that can be read,
    /// else from its words.
    fn new(id: u64, account: &str, html: Option<&str>, text: &str) -> ReplyEdit {
        let (body, styles) = imported(html, text);
        let mut e = ReplyEdit {
            compose: Compose { id, account: account.to_string(), body, styles, ..Default::default() },
            editor: SignatureEditor(crate::rich_edit::Editor::new(id)),
            server: html.filter(|h| !h.trim().is_empty() && h.len() <= MAX_REPLY_HTML).map(str::to_string),
            was: Default::default(),
        };
        e.was = e.parts();
        e
    }

    /// The HTML to write: the server's own while the reply is as it was read, else the editor's;
    /// none for a reply the server keeps as plain words, left as it was (it stays as it is).
    fn html(&self) -> Option<String> {
        let now = self.parts();
        if now != self.was {
            return Some(now.1);
        }
        self.server.clone()
    }

    /// The reply's plain words (no markers), and its HTML (no pictures: a reply carries none).
    fn parts(&self) -> (String, String) {
        let text = self.compose.body.trim_end().to_string();
        let mut styles = self.compose.styles.clone();
        styles.fit(&text);
        let html = without_pictures(&quatrelle_engine::mime::rich::to_html(&text, &styles));
        (text.chars().filter(|c| *c != PICTURE).collect(), html)
    }
}

/// A reply as text and styles: the server's HTML (when it's not too long to be trusted, and reads
/// as something), else its words. Pictures are left out, and nothing is fetched.
fn imported(html: Option<&str>, text: &str) -> (String, Styles) {
    if let Some(h) = html.filter(|h| !h.trim().is_empty() && h.len() <= MAX_REPLY_HTML) {
        let h = without_pictures(h);
        // Parsing hostile markup: whatever it does, the reply stays its words.
        if let Ok((body, styles)) = std::panic::catch_unwind(|| quatrelle_engine::mime::signature_html(&h))
            && !body.trim().is_empty()
        {
            let body: String = body.chars().filter(|c| *c != PICTURE).collect();
            let mut styles = styles;
            styles.fit(&body);
            return (body, styles);
        }
    }
    (text.to_string(), Styles::plain(text))
}

/// `html` without its `<img …>` tags.
fn without_pictures(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(i) = lower.get(at..).and_then(|r| r.find("<img")).map(|i| i + at) {
        out.push_str(html.get(at..i).unwrap_or_default());
        at = lower.get(i..).and_then(|r| r.find('>')).map_or(html.len(), |e| i + e + 1);
    }
    out.push_str(html.get(at..).unwrap_or_default());
    out
}

/// Automatic replies being edited.
#[derive(Clone, Debug, Default)]
pub struct VacationForm {
    pub account: String,
    pub enabled: bool,
    pub subject: String,
    pub text: String,
    /// Only between two days, at these times of day.
    pub dated: bool,
    pub from: String,
    pub until: String,
    /// The times of day on them (`HH:MM`, local).
    pub from_time: String,
    pub until_time: String,
    /// Exchange keeps a reply for people inside the organisation and one for those outside.
    pub exchange: bool,
    /// Outside gets a reply of its own.
    pub split: bool,
    pub external: String,
    /// Who outside gets one: `all`, `known` or `none`.
    pub outside: String,
    pub error: Option<String>,
    /// The server keeps HTML (Exchange, JMAP): the replies are edited formatted.
    pub rich: bool,
    /// IMAP: Quatrelle's Sieve script sends them, never to a list or bulk mail (issue #330).
    pub sieve: bool,
    /// IMAP (issue #243): the replies shown are another program's filters' (that script's),
    /// changed there, not here; and another program's filters run in place of Quatrelle's.
    pub sent_by: Option<String>,
    pub instead: Option<String>,
    /// IMAP (issue #330): another program's filters, run with Quatrelle's, send a reply too.
    pub also: Option<String>,
    /// The clock the times are shown in.
    pub clock: Clock,
    pub(crate) inside_edit: Option<Box<ReplyEdit>>,
    pub(crate) outside_edit: Option<Box<ReplyEdit>>,
}

impl VacationForm {
    /// The reply inside the organisation as words.
    fn words(&self) -> String {
        self.inside_edit.as_ref().map_or_else(|| self.text.clone(), |e| e.parts().0)
    }

    pub(crate) fn params(&self) -> serde_json::Value {
        let day = |d: &str| if self.dated && !d.trim().is_empty() { json!(d.trim()) } else { serde_json::Value::Null };
        let time =
            |d: &str, t: &str| if self.dated && !d.trim().is_empty() && !t.trim().is_empty() { json!(t.trim()) } else { serde_json::Value::Null };
        let mut p = json!({
            "account": self.account,
            "enabled": self.enabled,
            "subject": self.subject.trim(),
            "text": self.words(),
            "from": day(&self.from),
            "until": day(&self.until),
            "fromTime": time(&self.from, &self.from_time),
            "untilTime": time(&self.until, &self.until_time),
        });
        if let Some(e) = &self.inside_edit
            && !e.compose.body.trim().is_empty()
            && let Some(h) = e.html()
        {
            p["html"] = json!(h);
        }
        let split = self.exchange && self.split && self.outside != "none";
        if self.exchange {
            p["outside"] = json!(self.outside);
            if split {
                p["external"] = json!(self.outside_edit.as_ref().map_or_else(|| self.external.clone(), |e| e.parts().0));
            }
        }
        if split
            && let Some(e) = &self.outside_edit
            && let Some(h) = e.html()
        {
            p["externalHtml"] = json!(h);
        }
        p
    }

    /// Dates ticked with none set: as Outlook starts them, the next whole hour today until the
    /// same hour the next day.
    fn prefill(&mut self) {
        let next = self.clock.local(self.clock.now).div_euclid(3600).saturating_add(1).saturating_mul(3600);
        let (day, minutes) = (next.div_euclid(86_400), u32::try_from(next.rem_euclid(86_400) / 60).unwrap_or(0));
        self.from = quatrelle_engine::model::dates::day_string(day);
        self.until = quatrelle_engine::model::dates::day_string(day.saturating_add(1));
        (self.from_time, self.until_time) = (clock_string(minutes), clock_string(minutes));
    }
}

/// A time of day chosen among the half hours (and the one it has, when it's not on one).
fn time_choice(ui: &mut Ui, salt: &str, value: &mut String) {
    let mut options: Vec<String> = (0..48).map(|i| clock_string(i * 30)).collect();
    if !value.is_empty() && !options.contains(value) {
        options.push(value.clone());
        options.sort();
    }
    egui::ComboBox::from_id_salt(salt).width(64.0).selected_text(value.as_str()).show_ui(ui, |ui| {
        for o in &options {
            ui.selectable_value(value, o.clone(), o);
        }
    });
}

/// A reply's editor, in a frame.
fn reply_editor(ui: &mut Ui, t: &Tokens, e: &mut ReplyEdit, salt: &str, acts: &mut Vec<Action>) {
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(salt).max_height(120.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_min_height(72.0);
            let ReplyEdit { compose, editor, .. } = e;
            crate::rich_edit::body(ui, t, &mut editor.0, compose, None, acts, None);
            lines(ui, crate::rich_edit::body_id(compose));
            crate::rich_edit::link_dialog(ui, t, &mut editor.0, compose);
        });
    });
}

pub(super) fn vacation(ui: &mut Ui, f: &mut VacationForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(520.0);
    title(ui, t, "Automatic replies");
    ui.label(
        RichText::new(tl!(
            "Each sender gets one reply, not one for every message. They're kept on your mail server, so they work while this computer is off."
        ))
        .color(t.dim)
        .small(),
    );
    // Quatrelle's Sieve script answers no list (issue #330), whatever the server skips itself.
    if f.sieve {
        ui.label(RichText::new(tl!("Mailing lists, bulk mail and mail sent automatically get no reply.")).color(t.dim).small());
    }
    // Another program's filters on the server (issue #243: SOGo's took over, and its replies
    // showed as off here).
    if let Some(name) = &f.instead {
        ui.add_space(6.0);
        let text = tf!(
            "Quatrelle's automatic replies and rules on the server aren't running: another program made its own filters (“{name}”) the ones that run.",
            name = name
        );
        ui.add(egui::Label::new(RichText::new(text).color(t.warn).small()).wrap());
    }
    let theirs = f.sent_by.clone();
    if let Some(name) = &theirs {
        ui.add_space(6.0);
        let text = tf!(
            "These are the replies your other filters on the server (“{name}”) send: change them in the program that made them. Quatrelle's can be on only while those are off: the server sends one reply.",
            name = name
        );
        ui.add(egui::Label::new(RichText::new(text).color(t.dim).small()).wrap());
    }
    // Theirs on beside Quatrelle's (issue #330): the server would send neither.
    if let Some(name) = &f.also {
        ui.add_space(6.0);
        let text = tf!(
            "Your other filters on the server (“{name}”) send an automatic reply too. The server sends one at a time: with both on, it may send none and run none of your rules. Turn one of them off.",
            name = name
        );
        ui.add(egui::Label::new(RichText::new(text).color(t.warn).small()).wrap());
    }
    ui.add_space(8.0);
    ui.add_enabled_ui(theirs.is_none(), |ui| form(ui, f, t, acts));
    if let Some(e) = &f.error {
        ui.add_space(6.0);
        ui.label(RichText::new(e).color(t.danger));
    }
    let (ok, cancel) = buttons(ui, t, "Save", theirs.is_none() && (!f.enabled || !f.words().trim().is_empty()));
    if ok {
        f.error = None;
        acts.push(Action::Submit("account.setVacation", f.params()));
    }
    !cancel
}

/// The replies' fields: on or off, when, and what they say.
fn form(ui: &mut Ui, f: &mut VacationForm, t: &Tokens, acts: &mut Vec<Action>) {
    ui.radio_value(&mut f.enabled, false, tl!("Don't send automatic replies"));
    ui.radio_value(&mut f.enabled, true, tl!("Send automatic replies"));
    ui.add_enabled_ui(f.enabled, |ui| {
        ui.add_space(4.0);
        if ui.checkbox(&mut f.dated, tl!("Only between these times")).changed() && f.dated && f.from.trim().is_empty() && f.until.trim().is_empty() {
            f.prefill();
        }
        if f.dated {
            ui.horizontal_wrapped(|ui| {
                ui.label(tl!("From"));
                ui.add_sized([110.0, 26.0], egui::TextEdit::singleline(&mut f.from).hint_text(tl!("YYYY-MM-DD")));
                time_choice(ui, "vacation-from-time", &mut f.from_time);
                ui.label(tl!("Until"));
                ui.add_sized([110.0, 26.0], egui::TextEdit::singleline(&mut f.until).hint_text(tl!("YYYY-MM-DD")));
                time_choice(ui, "vacation-until-time", &mut f.until_time);
            });
        }
        ui.add_space(4.0);
        ui.add_sized([ui.available_width(), 26.0], egui::TextEdit::singleline(&mut f.subject).hint_text(tl!("Subject (optional)")));
        ui.add_space(4.0);
        let rows = if f.exchange { 4 } else { 6 };
        if f.exchange {
            ui.label(RichText::new(tl!("Inside my organization")).strong().small());
        }
        match &mut f.inside_edit {
            Some(e) => reply_editor(ui, t, e, "vacation-inside", acts),
            None => {
                let r =
                    ui.add(egui::TextEdit::multiline(&mut f.text).hint_text(tl!("I'm away until…")).desired_rows(rows).desired_width(f32::INFINITY));
                lines(ui, r.id);
            }
        }
        // Exchange: who outside the organisation gets a reply, and which (Outlook's two tabs).
        if f.exchange {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tl!("Outside my organization")).strong().small());
                for (code, label) in [("all", "Anyone"), ("known", "My contacts only"), ("none", "No one")] {
                    ui.radio_value(&mut f.outside, code.to_string(), tl!(label));
                }
            });
            if f.outside != "none" {
                ui.checkbox(&mut f.split, tl!("A different reply for them"));
                if f.split {
                    match &mut f.outside_edit {
                        Some(e) => reply_editor(ui, t, e, "vacation-outside", acts),
                        None => {
                            let r = ui
                                .add(
                                    egui::TextEdit::multiline(&mut f.external)
                                        .hint_text(tl!("I'm away until…"))
                                        .desired_rows(rows)
                                        .desired_width(f32::INFINITY),
                                )
                                .accessible_name(tl!("Outside my organization"));
                            lines(ui, r.id);
                        }
                    }
                }
            }
        }
    });
}

/// When the replies start and stop, as File › Info says it: each end's local day, with its time
/// unless it's the whole day (00:00 at the start, 23:59 at the end), the day written as the
/// interface's language writes it (issue #330).
pub(crate) fn shown_when(v: &Vacation, clock: &Clock) -> (Option<String>, Option<String>) {
    let one = |at: &Option<String>, day: &Option<String>, last: bool| match at.as_deref().and_then(moment) {
        Some(t) => {
            let (d, minutes) = local_parts(t, clock);
            let whole = minutes == if last { 23 * 60 + 59 } else { 0 };
            Some(crate::i18n::date(&if whole { d } else { format!("{d} {}", clock_string(minutes)) }))
        }
        None => day.as_deref().map(crate::i18n::date),
    };
    (one(&v.starts, &v.from, false), one(&v.ends, &v.until, true))
}

/// Whether the replies' last moment (or day) has gone by: the server sends no more, though
/// they're on (issue #330).
pub(crate) fn replies_ended(v: &Vacation, clock: &Clock) -> bool {
    match (v.ends.as_deref().and_then(moment), v.until.as_deref()) {
        (Some(t), _) => clock.now >= t,
        (None, Some(d)) => dates::day_string(dates::today(clock)).as_str() > d,
        (None, None) => false,
    }
}

/// Whether the server is sending these replies now: on, and inside their times (or days).
pub(crate) fn replies_now(v: &Vacation, clock: &Clock) -> bool {
    let started = match (v.starts.as_deref().and_then(moment), v.from.as_deref()) {
        (Some(t), _) => clock.now >= t,
        (None, Some(d)) => dates::day_string(dates::today(clock)).as_str() >= d,
        (None, None) => true,
    };
    v.enabled && started && !replies_ended(v, clock)
}

/// `account.setVacation`'s params turning `v` off: their words, days, moments and who outside gets
/// one kept for next time. No HTML: unchanged words keep the formatting the server has
/// (Exchange, Graph, JMAP), where the editor's copy could be cut or changed.
pub(crate) fn off_params(account: &str, v: &Vacation) -> serde_json::Value {
    serde_json::json!({
        "account": account,
        "enabled": false,
        "subject": v.subject,
        "text": v.text,
        "from": v.from,
        "until": v.until,
        "starts": v.starts,
        "ends": v.ends,
        "external": v.external,
        "outside": v.outside,
    })
}

impl Dialog {
    /// Automatic replies; `exchange`: the server keeps a reply for outside the organisation too;
    /// `rich`: it keeps the replies' HTML (Exchange, JMAP). The moments they start and stop are
    /// shown and set in the local zone of `clock`.
    pub fn vacation(account: &str, v: &Vacation, exchange: bool, rich: bool, clock: &Clock) -> Dialog {
        // Each end as its local day and time: the server's moment when it has one (the day it falls on
        // here is the one Outlook shows), else the day with its first or last minute (a script
        // written by an earlier Quatrelle keeps days alone).
        let end = |at: &Option<String>, day: &Option<String>, last: bool| -> (String, String) {
            match (at.as_deref().and_then(moment), day) {
                (Some(t), _) => {
                    let (day, minutes) = local_parts(t, clock);
                    (day, clock_string(minutes))
                }
                (_, Some(d)) => (d.clone(), clock_string(if last { 23 * 60 + 59 } else { 0 })),
                _ => (String::new(), String::new()),
            }
        };
        let ((from, from_time), (until, until_time)) = (end(&v.starts, &v.from, false), end(&v.ends, &v.until, true));
        let inside_edit = rich.then(|| Box::new(ReplyEdit::new(crate::rich_edit::VACATION_ID, account, v.html.as_deref(), &v.text)));
        let outside_edit = (rich && exchange).then(|| {
            Box::new(ReplyEdit::new(
                crate::rich_edit::VACATION_OUTSIDE_ID,
                account,
                v.external_html.as_deref(),
                v.external.as_deref().unwrap_or_default(),
            ))
        });
        Dialog::Vacation(Box::new(VacationForm {
            account: account.to_string(),
            enabled: v.enabled,
            subject: v.subject.clone(),
            text: v.text.clone(),
            dated: v.from.is_some() || v.until.is_some() || v.starts.is_some() || v.ends.is_some(),
            from,
            until,
            from_time,
            until_time,
            exchange,
            split: v.external.is_some(),
            external: v.external.clone().unwrap_or_default(),
            outside: if v.outside.is_empty() { "all".into() } else { v.outside.clone() },
            error: None,
            rich,
            sieve: false,
            sent_by: v.sent_by.clone(),
            instead: v.instead.clone(),
            also: v.also.clone(),
            clock: *clock,
            inside_edit,
            outside_edit,
        }))
    }
}

#[cfg(test)]
mod tests;
