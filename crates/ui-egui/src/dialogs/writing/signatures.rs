// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: the named signatures, one list for every account: one picked, made, renamed, copied
//! or deleted, written in a message editor of its own or in HTML; and which of them each
//! account's new messages, and its replies and forwards, get. Everything is changed in the form
//! alone until Save, so Cancel leaves all as it was.

use quatrelle_engine::{NamedSignature, SIGNATURE_NAME_MAX, SendBlock, SignatureUse, same_signature_name, signature_name};

use super::*;

/// The signatures being edited, and each account's choices.
#[derive(Clone, Debug)]
pub struct SignatureForm {
    /// The signatures, in the list's order; the one shown is `entries[at]`.
    pub(crate) entries: Vec<Entry>,
    pub(crate) at: usize,
    /// The accounts' choices, and the account whose are shown.
    pub(crate) uses: Vec<AccountUse>,
    pub(crate) account: usize,
    /// Opened from a message being written: shown over its window, and the one shown can be put
    /// into it.
    pub insert: bool,
    /// Asks before it deletes the one shown, which accounts use.
    asking: bool,
    /// The signatures as it opened.
    opened: Vec<NamedSignature>,
    /// How many were made here (each has an id of the form's own until it's kept).
    made: usize,
    /// Why they couldn't be kept.
    pub(crate) error: Option<String>,
    preview: Preview,
}

/// Where one written in HTML is shown as it will be, under its code: drawn there after the dialog
/// ([`signature_preview`]), as a message is drawn with the whole window's state at hand.
#[derive(Clone, Debug, Default)]
struct Preview {
    /// Its place this frame, in which layer, and what of it is in sight.
    at: Option<(egui::LayerId, Rect, Rect)>,
    /// How tall it was, last drawn.
    height: f32,
}

/// The tallest preview: past it, its end is cut (the dialog would be all preview).
const PREVIEW_H: f32 = 220.0;

impl Dialog {
    /// The signatures, on the one `account` uses (`insert`: opened from a message being written).
    pub fn signatures(s: &Session, account: &str, insert: bool) -> Dialog {
        Dialog::Signature(Box::new(SignatureForm::new(s, account, insert)))
    }
}

/// A signature being edited.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    id: String,
    pub name: String,
    pub compose: Compose,
    /// Written in HTML (sent as written), and that HTML.
    pub code: bool,
    pub html_code: String,
    /// As it's kept, for one that is.
    was: Option<NamedSignature>,
    editor: SignatureEditor,
}

/// Which signatures an account uses, by the entries' ids.
#[derive(Clone, Debug)]
pub(crate) struct AccountUse {
    id: String,
    name: String,
    pub choice: SignatureUse,
    was: SignatureUse,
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

impl Entry {
    fn new(id: String, name: String, sig: Option<&NamedSignature>, size: Option<u8>) -> Entry {
        let id_shown = crate::rich_edit::SIGNATURE_ID;
        let sig_or = sig.cloned().unwrap_or_default();
        Entry {
            id,
            name,
            code: sig_or.is_html(),
            html_code: sig_or.raw_html,
            compose: Compose { id: id_shown, body: sig_or.text, styles: sig_or.styles, inline: sig_or.pictures, size, ..Default::default() },
            was: sig.cloned(),
            editor: SignatureEditor(crate::rich_edit::Editor::new(id_shown)),
        }
    }

    #[cfg(test)]
    pub(crate) fn id_for_test(&self) -> String {
        self.id.clone()
    }

    /// Whether nothing is written in it.
    fn is_blank(&self) -> bool {
        if self.code { self.html_code.trim().is_empty() } else { self.compose.body.trim().is_empty() }
    }

    /// The signature as it's to be kept: as it was when nothing in it changed (an HTML one isn't
    /// cleaned again for being looked at), else made from what's written; `None` with no words.
    pub(crate) fn signature(&self) -> Result<Option<NamedSignature>, quatrelle_engine::CmdError> {
        let text = self.compose.body.trim_end();
        let mut styles = self.compose.styles.clone();
        styles.fit(text);
        let now = NamedSignature { text: text.to_string(), styles: styles.clone(), pictures: self.compose.inline.clone(), ..Default::default() };
        let same = |w: &&NamedSignature| if self.code { w.is_html() && w.raw_html == self.html_code } else { !w.is_html() && w.same_content(&now) };
        if let Some(was) = self.was.as_ref().filter(same) {
            return Ok(Some(was.clone()));
        }
        let pictures = self.compose.inline.clone();
        if self.is_blank() {
            Ok(None)
        } else if self.code {
            quatrelle_engine::signature_from_html(&self.html_code, pictures).map(Some)
        } else {
            quatrelle_engine::signature_from_text(text, styles, pictures)
        }
    }
}

impl SignatureForm {
    /// The signatures, the one `account` uses shown, and its choices; for an account that has
    /// none, a new one, to be added everywhere.
    pub fn new(s: &Session, account: &str, insert: bool) -> SignatureForm {
        let list = s.signatures();
        let size = s.prefs.compose_size;
        let entries = list.iter().map(|x| Entry::new(x.id.clone(), x.name.clone(), Some(x), size)).collect();
        let sends = |id: &str| !matches!(s.send_block(id), Some(SendBlock::NoAccount | SendBlock::DataFile | SendBlock::NoServer));
        let uses: Vec<AccountUse> = s
            .accounts
            .iter()
            .filter(|a| a.config.id == account || sends(&a.config.id))
            .map(|a| {
                let now = s.signature_use(&a.config.id);
                AccountUse { id: a.config.id.clone(), name: a.shown_name().to_string(), choice: now.clone(), was: now }
            })
            .collect();
        let mut f = SignatureForm {
            entries,
            at: 0,
            account: uses.iter().position(|u| u.id == account).unwrap_or(0),
            uses,
            insert,
            asking: false,
            opened: list.as_ref().clone(),
            made: 0,
            error: None,
            preview: Preview::default(),
        };
        let named = s.account(account).map(|a| a.config.signature_id.clone()).unwrap_or_default();
        let own = f.uses.get(f.account).and_then(|u| u.choice.new.clone().or_else(|| u.choice.replies.clone())).unwrap_or(named);
        match f.entries.iter().position(|e| e.id == own) {
            Some(at) => f.at = at,
            None => {
                f.add(None, size);
                let id = f.entries.get(f.at).map(|e| e.id.clone());
                if let Some(u) = f.uses.get_mut(f.account) {
                    u.choice = SignatureUse { new: id.clone(), replies: id };
                }
            }
        }
        f
    }

    pub(crate) fn entry(&self) -> Option<&Entry> {
        self.entries.get(self.at)
    }

    pub(crate) fn entry_mut(&mut self) -> Option<&mut Entry> {
        self.entries.get_mut(self.at)
    }

    /// A new signature, shown: blank, or a copy of the one shown (`copy`).
    fn add(&mut self, copy: Option<&Entry>, size: Option<u8>) {
        self.made = self.made.saturating_add(1);
        let id = format!("new-{}", self.made);
        let taken: Vec<&str> = self.entries.iter().map(|e| e.name.as_str()).collect();
        let wanted = copy.map_or(tl!("Signature"), |e| e.name.as_str());
        let name = quatrelle_engine::mime::rich::signatures::free_name(wanted, &taken);
        let (entry, at) = match copy {
            Some(e) => (Entry { id, name, was: None, ..e.clone() }, self.at.saturating_add(1)),
            None => (Entry::new(id, name, None, size), self.entries.len()),
        };
        self.at = at.min(self.entries.len());
        self.entries.insert(self.at, entry);
    }

    /// Take the one shown out: the accounts that used it add none there.
    fn remove(&mut self, size: Option<u8>) {
        if self.at >= self.entries.len() {
            return;
        }
        let gone = self.entries.remove(self.at).id;
        for u in &mut self.uses {
            for choice in [&mut u.choice.new, &mut u.choice.replies] {
                if choice.as_ref() == Some(&gone) {
                    *choice = None;
                }
            }
        }
        self.at = self.at.min(self.entries.len().saturating_sub(1));
        if self.entries.is_empty() {
            self.add(None, size);
        }
    }

    /// The signatures as they were kept when it opened.
    pub(crate) fn opened_with(&self) -> Vec<NamedSignature> {
        self.opened.clone()
    }

    /// The accounts whose new messages, or whose replies (`reply`), get the one shown.
    fn users(&self, reply: bool) -> Vec<&str> {
        let id = self.entry().map(|e| &e.id);
        let on = |u: &&AccountUse| if reply { u.choice.replies.as_ref() == id } else { u.choice.new.as_ref() == id };
        self.uses.iter().filter(on).filter(|_| id.is_some()).map(|u| u.name.as_str()).collect()
    }

    /// What's wrong with the name of the one shown, said under it.
    pub(crate) fn name_problem(&self) -> Option<&'static str> {
        let e = self.entry()?;
        let Some(name) = signature_name(&e.name) else { return Some(tl!("Give it a name.")) };
        let taken =
            self.entries.iter().enumerate().any(|(i, o)| i != self.at && signature_name(&o.name).is_some_and(|n| same_signature_name(&n, &name)));
        taken.then(|| tl!("Another signature has that name."))
    }

    /// What Save keeps, ids being those of the form: the signatures in order (each with what's
    /// kept of it now, for one that is), and the choices of the accounts that changed. The one
    /// that can't be kept is shown, why being the error. One made here and left blank is left out.
    pub(crate) fn kept(&mut self) -> Result<(Vec<NamedSignature>, Vec<(String, SignatureUse)>), quatrelle_engine::CmdError> {
        let mut list = Vec::new();
        for i in 0..self.entries.len() {
            let Some(e) = self.entries.get(i) else { continue };
            let sig = e.signature();
            if e.was.is_none() && matches!(&sig, Ok(None)) {
                continue;
            }
            let needs = || quatrelle_engine::CmdError::Params(quatrelle_engine::SIGNATURE_NEEDS_WORDS.into());
            match sig.and_then(|sig| sig.ok_or_else(needs)) {
                Ok(sig) => list.push(NamedSignature { id: e.id.clone(), name: signature_name(&e.name).unwrap_or_default(), ..sig }),
                Err(e) => {
                    self.at = i;
                    return Err(e);
                }
            }
        }
        let there = |id: Option<String>| id.filter(|id| list.iter().any(|s| s.id == *id));
        let uses = self
            .uses
            .iter()
            .map(|u| (u, SignatureUse { new: there(u.choice.new.clone()), replies: there(u.choice.replies.clone()) }))
            .filter(|(u, now)| u.was != *now)
            .map(|(u, now)| (u.id.clone(), now))
            .collect();
        Ok((list, uses))
    }
}

/// A list to choose from, named for a screen reader: `shown` now, each line of `lines` chosen by
/// its place.
fn choose(ui: &mut Ui, id: &str, label: &str, width: f32, shown: &str, lines: &[&str]) -> Option<usize> {
    let mut picked = None;
    let r = egui::ComboBox::from_id_salt(id).width(width).height(320.0).selected_text(shown).truncate().show_ui(ui, |ui| {
        for (i, l) in lines.iter().enumerate() {
            if ui.selectable_label(*l == shown, *l).clicked() {
                picked = Some(i);
            }
        }
    });
    ui.ctx().accesskit_node_builder(r.response.id, |n| n.set_label(label));
    picked
}

fn dim(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.label(RichText::new(text).color(t.dim).small());
}

pub(super) fn draw(ui: &mut Ui, f: &mut SignatureForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(ui.available_width().min(560.0));
    title(ui, t, "Signatures");
    let size = s.prefs.compose_size;
    let ok_name = f.name_problem().is_none();
    // Which one: picked from the list, a new one, a copy of it, or it deleted. A name to be put
    // right is, first.
    dim(ui, t, tl!("Signature"));
    ui.horizontal_wrapped(|ui| {
        let names: Vec<String> = f.entries.iter().map(|e| e.name.clone()).collect();
        let lines: Vec<&str> = names.iter().map(String::as_str).collect();
        let shown = lines.get(f.at).copied().unwrap_or_default();
        if let Some(i) = choose(ui, "signature-pick", tl!("Signature"), 230.0, shown, &lines).filter(|_| ok_name) {
            (f.at, f.asking, f.error) = (i, false, None);
        }
        if ui.add_enabled(ok_name, egui::Button::new(crate::i18n::tc("signature", "New"))).clicked() {
            f.add(None, size);
            (f.asking, f.error) = (false, None);
        }
        if ui.add_enabled(ok_name, egui::Button::new(tl!("Duplicate"))).clicked() {
            let copy = f.entry().cloned();
            f.add(copy.as_ref(), size);
            (f.asking, f.error) = (false, None);
        }
        if ui.button(tl!("Delete")).clicked() {
            // Asked when accounts use it: they're left with none there.
            if f.users(false).is_empty() && f.users(true).is_empty() {
                f.remove(size);
            } else {
                f.asking = true;
            }
            f.error = None;
        }
    });
    let who = |users: Vec<&str>| users.join(", ");
    let (new, replies) = (who(f.users(false)), who(f.users(true)));
    if f.asking {
        ui.add_space(4.0);
        ui.label(RichText::new(tl!("Delete it? These accounts would have no signature there:")).color(t.warn));
    }
    let color = if f.asking { t.warn } else { t.dim };
    if !new.is_empty() {
        ui.label(RichText::new(tf!("New messages: {accounts}", accounts = new)).color(color).small());
    }
    if !replies.is_empty() {
        ui.label(RichText::new(tf!("Replies and forwards: {accounts}", accounts = replies)).color(color).small());
    }
    if new.is_empty() && replies.is_empty() {
        dim(ui, t, tl!("No account adds it by itself."));
    }
    if f.asking {
        ui.horizontal(|ui| {
            if ui.button(tl!("Delete the signature")).clicked() {
                f.remove(size);
                f.asking = false;
            }
            if ui.button(tl!("Keep it")).clicked() {
                f.asking = false;
            }
        });
    }
    ui.add_space(6.0);
    let problem = f.name_problem();
    let names: Vec<String> = f.entries.iter().map(|e| e.name.clone()).collect();
    if let Some(e) = f.entries.get_mut(f.at) {
        dim(ui, t, tl!("Name"));
        let r = ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(f32::INFINITY).char_limit(SIGNATURE_NAME_MAX));
        r.ctx.accesskit_node_builder(r.id, |n| n.set_label(tl!("Name")));
        if let Some(p) = problem {
            ui.label(RichText::new(p).color(t.danger).small());
        }
        ui.add_space(6.0);
        editor(ui, t, e, &mut f.preview, acts);
    }
    ui.add_space(8.0);
    choices(ui, f, t, &names);
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let ready = f.name_problem().is_none();
    if !f.insert {
        let (ok, cancel) = buttons(ui, t, "Save", ready);
        if ok {
            acts.push(Action::SaveSignatures { insert: false });
        }
        return !cancel;
    }
    // From a message: kept and put in it, or only kept.
    let mut keep = true;
    let mut save = None;
    button_row(ui, |ui| {
        if widgets::primary_button(ui, "Save and insert", t, ready).clicked() {
            save = Some(true);
        }
        if ui.add_enabled(ready, egui::Button::new(tl!("Save"))).clicked() {
            save = Some(false);
        }
        if ui.button(tl!("Cancel")).clicked() {
            keep = false;
        }
    });
    if save.is_none() && keep && ready && enter(ui) {
        save = Some(true);
    }
    if let Some(insert) = save {
        acts.push(Action::SaveSignatures { insert });
    }
    keep
}

/// The signature itself: formatted here, or written in HTML (its layout kept: a logo beside the
/// name).
fn editor(ui: &mut Ui, t: &Tokens, e: &mut Entry, preview: &mut Preview, acts: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut e.code, false, tl!("Formatted"));
        ui.selectable_value(&mut e.code, true, tl!("HTML code"));
    });
    if e.code {
        dim(ui, t, tl!("Paste the signature's HTML: it's sent as written (scripts and forms taken out), its layout kept."));
        egui::ScrollArea::vertical().id_salt("signature-code").max_height(120.0).show(ui, |ui| {
            let r =
                ui.add(egui::TextEdit::multiline(&mut e.html_code).code_editor().desired_rows(7).desired_width(f32::INFINITY).char_limit(200_000));
            r.ctx.accesskit_node_builder(r.id, |n| n.set_label(tl!("HTML code")));
            lines(ui, r.id);
        });
        if !e.html_code.trim().is_empty() {
            dim(ui, t, tl!("Preview (pictures on the web aren't loaded here)"));
            let room = vec2(ui.available_width(), preview.height.clamp(48.0, PREVIEW_H) + 16.0);
            let (at, _) = ui.allocate_exact_size(room, Sense::hover());
            ui.painter().rect_stroke(at, 4.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
            preview.at = Some((ui.layer_id(), at.shrink(8.0), ui.clip_rect()));
        }
        return;
    }
    dim(ui, t, tl!("Paste one from Outlook or Word and it keeps its look; Ctrl+B, Ctrl+I and Ctrl+U format it."));
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("signature-text").max_height(180.0).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_min_height(180.0);
            let Entry { compose, editor, .. } = e;
            crate::rich_edit::body(ui, t, &mut editor.0, compose, None, acts, None);
            lines(ui, crate::rich_edit::body_id(compose));
            crate::rich_edit::link_dialog(ui, t, &mut editor.0, compose);
        });
    });
    // A logo or other picture, from a file (a picture pasted from a web page or another program
    // isn't kept: it points at the web or at that program's files).
    if widgets::tool_button(ui, crate::Icon::Image, "Pictures", t, true)
        .on_hover_text(tl!("Add a picture to the signature, such as a logo, from a file"))
        .clicked()
    {
        acts.push(Action::SignaturePicture);
    }
}

/// Which signature each account adds by itself, as Outlook chooses it: one account at a time,
/// one for its new messages and one for its replies and forwards, or none.
fn choices(ui: &mut Ui, f: &mut SignatureForm, t: &Tokens, names: &[String]) {
    ui.label(RichText::new(tl!("Added by itself")).color(t.text).strong());
    let accounts: Vec<String> = f.uses.iter().map(|u| u.name.clone()).collect();
    let shown = accounts.get(f.account).cloned().unwrap_or_default();
    if accounts.len() > 1 {
        dim(ui, t, tl!("Account"));
        let lines: Vec<&str> = accounts.iter().map(String::as_str).collect();
        if let Some(i) = choose(ui, "signature-account", tl!("Account"), 320.0, &shown, &lines) {
            f.account = i;
        }
    } else {
        dim(ui, t, &shown);
    }
    let ids: Vec<String> = f.entries.iter().map(|e| e.id.clone()).collect();
    let Some(u) = f.uses.get_mut(f.account) else { return };
    let none = crate::i18n::tc("signature", "None");
    let mut lines = vec![none];
    lines.extend(names.iter().map(String::as_str));
    ui.horizontal_wrapped(|ui| {
        for (id, label, choice) in
            [("signature-new", tl!("New messages"), &mut u.choice.new), ("signature-replies", tl!("Replies and forwards"), &mut u.choice.replies)]
        {
            ui.vertical(|ui| {
                dim(ui, t, label);
                let at = choice.as_ref().and_then(|c| ids.iter().position(|i| i == c));
                let shown = at.and_then(|i| names.get(i)).map_or(none, String::as_str);
                if let Some(i) = choose(ui, id, label, 230.0, shown, &lines) {
                    *choice = i.checked_sub(1).and_then(|i| ids.get(i)).cloned();
                }
            });
        }
    });
}

/// The signature written in HTML that the dialog shows, drawn as a message shows it in the place
/// the dialog left for it, once it's drawn.
pub(crate) fn signature_preview(ctx: &egui::Context, d: &mut Dialog, s: &Session, st: &mut crate::UiState) {
    let Dialog::Signature(f) = d else { return };
    let Some((layer, at, seen)) = f.preview.at.take() else { return };
    let Some(e) = f.entries.get(f.at).filter(|e| e.code) else { return };
    let html = quatrelle_engine::mime::layout::clean_html(&e.html_code);
    let room = egui::UiBuilder::new().layer_id(layer).max_rect(at);
    let mut ui = Ui::new(ctx.clone(), egui::Id::unique("signature-preview"), room);
    ui.set_clip_rect(seen.intersect(at));
    // To look at: nothing in it is clicked, nor greyed for it.
    ui.visuals_mut().disabled_alpha = 1.0;
    ui.disable();
    crate::reading::html_preview(s, st, &mut ui, &html, &e.compose.inline);
    let height = ui.min_rect().height();
    if (height - f.preview.height).abs() > 0.5 {
        f.preview.height = height;
        ctx.request_repaint();
    }
}
