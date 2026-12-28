// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Answering an invitation: each answer (Accept, Tentative, Decline) opens a menu of how its
//! organizer is told, wherever it's offered (the invitation's card, the meeting's window and
//! dialog, its menu in the calendar): with a few words written first ([`AnswerForm`]), at once,
//! or not at all. The commands (`invite.respond`, `invite.respondFor`, `event.respond`) open nothing: what's chosen or
//! written here is handed to them (`send`, `note`).

use quatrelle_engine::model::MessageKey;
use quatrelle_engine::model::job::Principal;
use quatrelle_engine::model::pim::MAX_ANSWER_NOTE;

use super::*;

/// The answers: name, code, and its icon on a card or a ribbon.
pub const ANSWERS: [(&str, &str, Icon); 3] =
    [("Accept", "accepted", Icon::Read), ("Tentative", "tentative", Icon::Clock), ("Decline", "declined", Icon::Close)];

/// The answer given (`ACCEPTED`…), said; `None`: none yet.
pub fn answer_said(answer: &str) -> Option<&'static str> {
    match answer.to_ascii_uppercase().as_str() {
        "ACCEPTED" => Some("You accepted."),
        "TENTATIVE" => Some("You said maybe."),
        "DECLINED" => Some("You declined."),
        _ => None,
    }
}

/// What's answered, with which answer, and the words that go with it.
#[derive(Clone, Debug)]
pub struct AnswerForm {
    /// The meeting in the calendar; `None`: the invitation in the message `key`.
    pub uid: Option<String>,
    /// The copy of the meeting answered: the one its menu or its window was opened from, never
    /// another calendar's under the same UID.
    pub copy: EventCopy,
    /// The invitation's message: answered only while it's the one open (its window's, or the
    /// reading pane's).
    pub key: Option<MessageKey>,
    /// In whose name, when the invitation was received for someone else: said beside the words, and
    /// to the command.
    pub whose: Option<Principal>,
    pub summary: String,
    /// `accepted`, `tentative` or `declined`.
    pub answer: &'static str,
    /// The user's words to the organizer.
    pub note: String,
    /// The meeting's window that asked it, whose own command it is; `0` for the main window's.
    pub window: u64,
    pub error: Option<String>,
}

impl AnswerForm {
    /// The answer to the meeting `uid`, on the `copy` of it acted on.
    pub fn meeting(uid: &str, summary: &str, answer: &'static str, copy: &EventCopy) -> AnswerForm {
        AnswerForm {
            uid: Some(uid.to_string()),
            copy: copy.clone(),
            key: None,
            whose: None,
            summary: summary.to_string(),
            answer,
            note: String::new(),
            window: 0,
            error: None,
        }
    }

    /// The answer the server refused, to give again with its words: the whole meeting's (one
    /// occurrence's isn't given from here).
    pub fn again(r: &quatrelle_engine::RefusedAnswer) -> Option<AnswerForm> {
        let (_, code, _) = ANSWERS.iter().find(|(_, code, _)| r.answer.eq_ignore_ascii_case(code)).filter(|_| r.occurrence.is_none())?;
        Some(AnswerForm { note: r.note.clone(), ..AnswerForm::meeting(&r.uid, &r.summary, code, &EventCopy::at(&r.account, &r.calendar)) })
    }

    /// The answer to the invitation in the open message `key`.
    pub fn invitation(key: &MessageKey, summary: &str, answer: &'static str) -> AnswerForm {
        AnswerForm { uid: None, key: Some(key.clone()), ..AnswerForm::meeting("", summary, answer, &EventCopy::default()) }
    }

    /// The answer, in someone else's name, to the invitation in the open message `key` received for them.
    pub fn for_someone(key: &MessageKey, summary: &str, answer: &'static str, whose: &Principal) -> AnswerForm {
        AnswerForm { whose: Some(whose.clone()), ..AnswerForm::invitation(key, summary, answer) }
    }

    fn command(&self) -> &'static str {
        if self.whose.is_some() {
            "invite.respondFor"
        } else if self.uid.is_some() {
            "event.respond"
        } else {
            "invite.respond"
        }
    }

    /// The command's parameters; `send`: the organizer is told.
    fn params(&self, send: bool) -> Value {
        let mut p = json!({"answer": self.answer});
        if let Some(uid) = &self.uid {
            p["uid"] = json!(uid);
        }
        if let Some(who) = &self.whose {
            p["for"] = json!(who.address);
        }
        if !send {
            p["send"] = json!(false);
        } else if !self.note.trim().is_empty() {
            p["note"] = json!(self.note);
        }
        self.copy.named(p)
    }

    /// Its answer's name, as the buttons have it.
    fn label(&self) -> &'static str {
        ANSWERS.iter().find(|(_, code, _)| *code == self.answer).map_or("Accept", |(label, _, _)| label)
    }
}

/// The menu of an answer `f`: how the organizer is told. `submits`: from a dialog or a window
/// that closes once it's answered, and says why when it can't be.
pub fn answer_choices(ui: &mut Ui, f: &AnswerForm, submits: bool, acts: &mut Vec<Action>) {
    let mut run = |send: bool| {
        let (id, p) = (f.command(), f.params(send));
        acts.push(if submits { Action::Submit(id, p) } else { Action::Run(id, p) });
    };
    let entry = |ui: &mut Ui, icon: Icon, label: &str| ui.button((widgets::menu_icon(Some(icon)), tl!(label))).clicked();
    let noted = entry(ui, Icon::Edit, "Add a message…");
    if entry(ui, Icon::Send, "Send only the answer") {
        run(true);
        ui.close();
    }
    if entry(ui, Icon::Close, "Don't tell the organizer") {
        run(false);
        ui.close();
    }
    if noted {
        acts.push(Action::Dialog(Dialog::AnswerNote(Box::new(f.clone()))));
        ui.close();
    }
}

/// The words written before the answer goes; whether the dialog stays open.
pub fn answer_note(ui: &mut Ui, f: &mut AnswerForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0);
    form_header(ui, t, Ok(Icon::Reply), "Answer with a message");
    ui.add(egui::Label::new(RichText::new(f.summary.as_str()).color(t.dim)).truncate());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(tl!("Your answer:")).color(t.dim));
        ui.label(RichText::new(tl!(f.label())).color(t.text));
    });
    if let Some(who) = &f.whose {
        let line = tf!("In the name of {who}", who = crate::reading::whole_name(who));
        ui.add(egui::Label::new(RichText::new(line).color(t.text)).wrap());
    }
    ui.add_space(6.0);
    // A long message scrolls: its buttons stay in reach.
    let edit = egui::TextEdit::multiline(&mut f.note)
        .hint_text(tl!("Message to the organizer"))
        .char_limit(MAX_ANSWER_NOTE)
        .desired_rows(5)
        .desired_width(f32::INFINITY)
        .margin(Margin::symmetric(8, 6));
    let r = egui::ScrollArea::vertical().id_salt("answer-note").max_height(180.0).show(ui, |ui| ui.add(edit)).inner;
    crate::dialogs::lines(ui, r.id);
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    // A refusal is for what was sent: gone once the words change.
    if r.changed() {
        f.error = None;
    }
    if let Some(e) = &f.error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
    }
    footer_rule(ui, t);
    let mut keep = true;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if widgets::accent_button(ui, Icon::Send, "Send the answer", t, true).clicked() || crate::dialogs::enter(ui) {
            // The message it answers may have been left since: never another one's invitation.
            let open = f.uid.is_some() || s.reading.as_ref().is_some_and(|r| f.key.as_ref() == Some(&r.key));
            if !open {
                f.error = Some(crate::i18n::error("the invitation isn't open any more"));
            } else if f.window == 0 {
                acts.push(Action::Submit(f.command(), f.params(true)));
            } else {
                acts.push(Action::ForEvent(f.window, f.command(), f.params(true)));
            }
        }
        if ui.button(tl!("Cancel")).clicked() {
            keep = false;
        }
    });
    keep
}
