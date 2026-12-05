// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: an account's automatic replies (`replies.rs`) and signature.

use super::*;

mod replies;
pub use replies::VacationForm;
pub(crate) use replies::{off_params, replies_ended, replies_now, shown_when};

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, _s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::Signature(f) => {
            ui.set_width(480.0);
            title(ui, t, "Signature");
            ui.label(
                RichText::new(tl!("Paste one from Outlook or Word and it keeps its look; Ctrl+B, Ctrl+I and Ctrl+U format it.")).color(t.dim).small(),
            );
            ui.add_space(4.0);
            // Formatted here, or written in HTML (its layout kept: a logo beside the name).
            ui.horizontal(|ui| {
                ui.selectable_value(&mut f.code, false, tl!("Formatted"));
                ui.selectable_value(&mut f.code, true, tl!("HTML code"));
            });
            if f.code {
                ui.label(
                    RichText::new(tl!("Paste the signature's HTML: it's sent as written (scripts and forms taken out), its layout kept."))
                        .color(t.dim)
                        .small(),
                );
                egui::ScrollArea::vertical().id_salt("signature-code").max_height(220.0).auto_shrink([false, false]).show(ui, |ui| {
                    let r = ui.add(
                        egui::TextEdit::multiline(&mut f.html_code).code_editor().desired_rows(10).desired_width(f32::INFINITY).char_limit(200_000),
                    );
                    lines(ui, r.id);
                });
            } else {
                egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("signature-text").max_height(220.0).auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_min_height(220.0);
                        let SignatureForm { compose, editor, .. } = &mut **f;
                        crate::rich_edit::body(ui, t, &mut editor.0, compose, None, acts, None);
                        lines(ui, crate::rich_edit::body_id(compose));
                        crate::rich_edit::link_dialog(ui, t, &mut editor.0, compose);
                    });
                });
                // A logo or other picture, from a file (a picture pasted from a web page or another
                // program isn't kept: it points at the web or at that program's files).
                if crate::widgets::tool_button(ui, crate::Icon::Image, "Pictures", t, true)
                    .on_hover_text(tl!("Add a picture to the signature, such as a logo, from a file"))
                    .clicked()
                {
                    acts.push(Action::SignaturePicture);
                }
            }
            // When it's added, as Outlook chooses it (the Signature button adds it anywhere).
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut f.on_new, tl!("Add it to new messages"));
                ui.checkbox(&mut f.on_replies, tl!("Add it to replies and forwards"));
            });
            let (ok, cancel) = buttons(ui, t, if f.insert { "Save and insert" } else { "Save" }, true);
            if ok && f.code {
                acts.push(Action::Run(
                    "account.setSignature",
                    json!({"account": f.account, "signature": "", "rawHtml": f.html_code, "newMessages": f.on_new, "replies": f.on_replies}),
                ));
                if f.insert {
                    acts.push(Action::InsertSignature);
                }
                return false;
            }
            if ok {
                // The editor's own styles go with the text, as they are: every size, typeface,
                // underline and alignment comes back the same in each message.
                let text = f.compose.body.trim_end().to_string();
                let mut styles = f.compose.styles.clone();
                styles.fit(&text);
                let styles = (!styles.is_plain()).then_some(styles);
                acts.push(Action::Run(
                    "account.setSignature",
                    json!({"account": f.account, "signature": text, "styles": styles, "newMessages": f.on_new, "replies": f.on_replies, "pictures": f.compose.inline}),
                ));
                if f.insert && !text.trim().is_empty() {
                    acts.push(Action::InsertSignature);
                }
                return false;
            }
            !cancel
        }
        Dialog::Vacation(f) => replies::vacation(ui, f, t, acts),
        // Every other kind is shown by its own group (`body`).
        _ => true,
    }
}

/// The signature editor: the account's signature in a message editor of its own, so it can be
/// formatted, or pasted from Outlook with its look.
#[derive(Clone, Debug)]
pub struct SignatureForm {
    pub account: String,
    pub compose: Compose,
    /// Written in HTML (sent as written), and that HTML.
    pub code: bool,
    pub html_code: String,
    /// Added to new messages; to replies and forwards (Outlook's two choices).
    pub on_new: bool,
    pub on_replies: bool,
    /// Opened from a message being written: shown over its window, and put into it.
    pub insert: bool,
    editor: SignatureEditor,
}

impl SignatureForm {
    pub fn new(s: &Session, account: &str, insert: bool) -> SignatureForm {
        let (body, styles) = s.signature_rich(account);
        let config = s.account(account).map(|a| a.config.clone()).unwrap_or_default();
        SignatureForm {
            code: !config.signature_raw_html.trim().is_empty(),
            html_code: config.signature_raw_html.clone(),
            on_new: !config.signature_not_new,
            on_replies: !config.signature_not_replies,
            account: account.to_string(),
            compose: Compose {
                id: crate::rich_edit::SIGNATURE_ID,
                account: account.to_string(),
                body,
                styles,
                inline: s.signature_pictures(account),
                ..Default::default()
            },
            insert,
            editor: SignatureEditor(crate::rich_edit::Editor::new(crate::rich_edit::SIGNATURE_ID)),
        }
    }
}

/// The editor's state (undo, the selection); a copy starts afresh.
pub(crate) struct SignatureEditor(pub crate::rich_edit::Editor);

impl Clone for SignatureEditor {
    fn clone(&self) -> SignatureEditor {
        SignatureEditor(crate::rich_edit::Editor::new(self.0.id))
    }
}

impl std::fmt::Debug for SignatureEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SignatureEditor")
    }
}
