// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What's done with the open message's files: opened (asked first when that can run something),
//! saved one by one or all at once, dragged out, handed to a Craft app; downloaded in the browser.

use super::*;

impl MailApp {
    /// An action on the open message's files (`Action::OpenAttachment` and the like), done.
    pub(super) fn attachment_act(&mut self, a: Action) {
        match a {
            Action::DragOut(i) => {
                if self.services.can_drag_out() {
                    self.ui.drag_out = self.attachment_to_temp(i, false);
                }
            }
            Action::OpenInCraft(i, cmd) => {
                let Some(app) = self.ui.craft_apps.iter().find(|(c, _)| *c == cmd).map(|(_, p)| p.clone()) else { return };
                if let Some(path) = self.attachment_to_temp(i, true)
                    && let Err(e) = self.services.open_with(&app, &path)
                {
                    self.session.notice(tf!("{app} couldn't open it: {error}", app = app.display(), error = e), true);
                }
            }
            Action::SaveAttachment(i) | Action::OpenAttachment(i) | Action::OpenAttachmentNow(i) if self.services.downloads() => {
                let name = quatrelle_engine::mime::sanitize_filename(&self.attachment_name(i));
                match self.session.attachment_bytes(i) {
                    Ok(b) => self.services.download(&name, &b),
                    Err(e) => self.session.notice(e.to_string(), true),
                }
            }
            Action::SaveAll if self.services.downloads() => {
                let files: Vec<(usize, String)> = self
                    .session
                    .reading
                    .as_ref()
                    .and_then(|r| r.parsed.as_ref())
                    .map(|p| p.attachments.iter().filter(|a| !a.inline).map(|a| (a.index, a.name.clone())).collect())
                    .unwrap_or_default();
                for (i, name) in files {
                    if let Ok(b) = self.session.attachment_bytes(i) {
                        self.services.download(&quatrelle_engine::mime::sanitize_filename(&name), &b);
                    }
                }
            }
            Action::SaveAll | Action::SaveAttachments(_) => {
                let (indices, again) = match &a {
                    Action::SaveAttachments(v) => (json!(v), Action::SaveAttachments(v.clone())),
                    _ => (Value::Null, Action::SaveAll),
                };
                if let Some(dir) = self.file_answer_one(FileAsk::Folder, again) {
                    match self.session.run("attachment.saveAll", &json!({"dir": dir.to_string_lossy(), "indices": indices})) {
                        Ok(v) => {
                            let n = v.get("saved").and_then(Value::as_array).map_or(0, Vec::len);
                            self.session.notice(tf!("Saved {n} attachments in {folder}", n = n, folder = dir.display()), false);
                        }
                        Err(e) => self.session.notice(e.to_string(), true),
                    }
                }
            }
            Action::SaveAttachment(i) => {
                let name = self.attachment_name(i);
                if let Some(path) = self.file_answer_one(FileAsk::Save(name), Action::SaveAttachment(i)) {
                    self.run("attachment.save", json!({"index": i, "path": path.to_string_lossy()}));
                }
            }
            Action::OpenAttachment(i) => {
                let name = quatrelle_engine::mime::sanitize_filename(&self.attachment_name(i));
                // A page whose scripts would run, a document whose macros would, or a file whose
                // name says nothing, by its name and the type its sender declared: asked first.
                if let Some(risk) = quatrelle_engine::mime::open_risk(&name, &self.attachment_mime(i))
                    && let Some(key) = self.session.reading.as_ref().map(|r| r.key.clone())
                {
                    self.ui.dialog = Some(Dialog::RiskyAttachment { key, index: i, name, risk });
                    return;
                }
                // An Outlook message file (.msg) opens in Quatrelle too, as one opened with it
                // is (upstream #434): saved for reading, read by the network layer, shown in a
                // window of its own. In the browser, it's still downloaded.
                if !self.services.downloads()
                    && quatrelle_engine::mime::is_outlook_message_file(&self.attachment_mime(i), &self.attachment_name(i))
                    && let Some(path) = self.attachment_to_temp(i, false)
                {
                    self.open_handed(&path.to_string_lossy());
                    return;
                }
                self.open_attachment(i, &name);
            }
            Action::OpenAttachmentNow(i) => {
                let name = quatrelle_engine::mime::sanitize_filename(&self.attachment_name(i));
                self.open_attachment(i, &name);
            }
            Action::OpenComposeAttachment(i) | Action::OpenComposeAttachmentNow(i) => {
                if self.services.downloads() {
                    if let Some(a) = self.session.compose.as_ref().and_then(|c| c.attachments.get(i)) {
                        self.services.download(&quatrelle_engine::mime::sanitize_filename(&a.name), &a.data);
                    }
                    return;
                }
                self.open_compose_attachment(i, matches!(a, Action::OpenComposeAttachmentNow(_)));
            }
            Action::OpenAttachedMessage(i) => self.open_attached_message(i),
            Action::OpenLooseAttachment { key, index } => self.open_loose_attachment(&key, index),
            Action::SaveLooseAttachment { key, index } => {
                let name = self.session.loose(&key).and_then(|l| l.parsed.attachments.iter().find(|a| a.index == index)).map(|a| a.name.clone());
                let name = name.unwrap_or_else(|| "attachment".into());
                if let Some(path) = self.file_answer_one(FileAsk::Save(name), Action::SaveLooseAttachment { key: key.clone(), index }) {
                    self.run("loose.saveAttachment", json!({"key": key.to_id(), "index": index, "path": path.to_string_lossy()}));
                }
            }
            Action::SaveLoose(key) => {
                let subject = self.session.loose(&key).map(|l| l.parsed.subject.trim().to_string()).unwrap_or_default();
                let stem: String =
                    quatrelle_engine::mime::sanitize_filename(if subject.is_empty() { "message" } else { &subject }).chars().take(80).collect();
                if let Some(path) = self.file_answer_one(FileAsk::Save(format!("{stem}.eml")), Action::SaveLoose(key.clone())) {
                    self.run("loose.save", json!({"key": key.to_id(), "path": path.to_string_lossy()}));
                }
            }
            Action::ShowAttachedPictures { key, parsed, encrypted } => {
                // Kept for the session, so many at most.
                if self.ui.attached_pictures.len() >= 1_000 {
                    self.ui.attached_pictures.clear();
                }
                self.ui.attached_pictures.insert(key);
                self.session.show_pictures_of(&parsed, encrypted);
            }
            _ => {}
        }
    }

    /// Open the email attached to the message read as its file `i` in a window of its own, as
    /// Outlook opens one: brought to the front when it's open already. One that can't be read as
    /// an email goes to its program, as any other file.
    fn open_attached_message(&mut self, i: usize) {
        match self.session.run("message.openAttached", &json!({"index": i})) {
            Ok(v) => self.raise_loose(&v),
            Err(_) => {
                let name = quatrelle_engine::mime::sanitize_filename(&self.attachment_name(i));
                self.open_attachment(i, &name);
            }
        }
    }

    /// Open file `index` of the message read apart under `key`: an email in a window of its own;
    /// another file in its program, written to a temporary folder first (never one that runs
    /// code: the engine refuses), or saved where the user says when it could act by itself (a
    /// page's scripts, a document's macros).
    fn open_loose_attachment(&mut self, key: &MessageKey, index: usize) {
        let Some(a) = self.session.loose(key).and_then(|l| l.parsed.attachments.iter().find(|a| a.index == index)).cloned() else { return };
        if quatrelle_engine::mime::text_preview_kind(&a.mime, &a.name) == Some("message") {
            match self.session.run("message.openAttached", &json!({"key": key.to_id(), "index": index})) {
                Ok(v) => self.raise_loose(&v),
                Err(e) => self.session.notice(e.to_string(), true),
            }
            return;
        }
        // An Outlook message file attached to a message open apart, as one of the message read:
        // saved for reading, then opened as one handed to Quatrelle is.
        if !self.services.downloads() && quatrelle_engine::mime::is_outlook_message_file(&a.mime, &a.name) && self.ui.has_files {
            let Some(dir) = quatrelle_engine::store::scratch_dir("open") else { return };
            let path = dir.join(quatrelle_engine::mime::sanitize_filename(&a.name));
            if self.session.run("loose.saveAttachment", &json!({"key": key.to_id(), "index": index, "path": path.to_string_lossy()})).is_ok() {
                self.open_handed(&path.to_string_lossy());
                return;
            }
        }
        let name = quatrelle_engine::mime::sanitize_filename(&a.name);
        if quatrelle_engine::mime::open_risk(&name, &a.mime).is_some() || !self.ui.has_files {
            self.attachment_act(Action::SaveLooseAttachment { key: key.clone(), index });
            return;
        }
        let Some(dir) = quatrelle_engine::store::scratch_dir("open") else {
            self.session.notice(tl!("There's no folder to put the attachment in for another app"), true);
            return;
        };
        let path = dir.join(&name);
        let saved =
            self.session.run("loose.saveAttachment", &json!({"key": key.to_id(), "index": index, "path": path.to_string_lossy(), "open": true}));
        let opened = saved.map_err(|e| e.to_string()).and_then(|_| self.services.open_path(&path));
        if let Err(e) = opened {
            self.session.notice(tf!("{name} could not be opened: {error}", name = name, error = e), true);
        }
    }

    /// Write an attachment to a temporary file to hand to another app: dragged out (a copy, as
    /// saving), or to be opened (never a program, script or shortcut: the engine refuses).
    pub(crate) fn attachment_to_temp(&mut self, i: usize, open: bool) -> Option<PathBuf> {
        if !self.ui.has_files {
            return None;
        }
        let name = self.attachment_name(i);
        let Some(dir) = quatrelle_engine::store::scratch_dir("open") else {
            self.session.notice(tl!("There's no folder to put the attachment in for another app"), true);
            return None;
        };
        let path = dir.join(quatrelle_engine::mime::sanitize_filename(&name));
        match self.session.run("attachment.save", &json!({"index": i, "path": path.to_string_lossy(), "open": open})) {
            Ok(_) => Some(path),
            Err(e) => {
                self.session.notice(e.to_string(), true);
                None
            }
        }
    }

    /// A file of the message being written, opened in another app as one in a message read is:
    /// written to the temporary folder first (never one that runs code: the engine refuses,
    /// upstream #77ad7279f), or downloaded in the browser. A page, a document with macros or a
    /// file whose name says nothing asks first (unless `asked`): a forward's files come from
    /// their sender.
    fn open_compose_attachment(&mut self, i: usize, asked: bool) {
        let Some(c) = self.session.compose.as_ref() else { return };
        let Some(a) = c.attachments.get(i) else { return };
        let compose = c.id;
        let name = quatrelle_engine::mime::sanitize_filename(&a.name);
        if !self.ui.has_files {
            return;
        }
        if !asked && let Some(risk) = quatrelle_engine::mime::open_risk(&name, &a.mime) {
            // Asked where the message is written (its own window when it has one).
            self.ui.dialog = Some(Dialog::RiskyComposeAttachment { compose, index: i, name, risk });
            self.ui.dialog_for = Some(compose);
            return;
        }
        let Some(dir) = quatrelle_engine::store::scratch_dir("open") else {
            self.session.notice(tl!("There's no folder to put the attachment in for another app"), true);
            return;
        };
        let path = dir.join(&name);
        let saved = self.session.run("compose.saveAttachment", &json!({"index": i, "path": path.to_string_lossy(), "open": true}));
        let opened = saved.map_err(|e| e.to_string()).and_then(|_| self.services.open_path(&path));
        if let Err(e) = opened {
            self.session.notice(tf!("{name} could not be opened: {error}", name = name, error = e), true);
        }
    }

    /// Hand an attachment to the program that opens it, saying so when that fails.
    fn open_attachment(&mut self, i: usize, name: &str) {
        if let Some(path) = self.attachment_to_temp(i, true)
            && let Err(e) = self.services.open_path(&path)
        {
            self.session.notice(tf!("{name} could not be opened: {error}", name = name, error = e), true);
        }
    }

    pub(crate) fn attachment_name(&self, i: usize) -> String {
        self.session
            .reading
            .as_ref()
            .and_then(|r| r.parsed.as_ref())
            .and_then(|p| p.attachments.iter().find(|a| a.index == i))
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "attachment".into())
    }

    /// The media type the sender declared for an attachment of the message being read.
    pub(crate) fn attachment_mime(&self, i: usize) -> String {
        self.session
            .reading
            .as_ref()
            .and_then(|r| r.parsed.as_ref())
            .and_then(|p| p.attachments.iter().find(|a| a.index == i))
            .map(|a| a.mime.clone())
            .unwrap_or_default()
    }

    /// Every attachment of the message being read, selected (Ctrl+A in its attachments).
    pub(crate) fn select_all_attachments(&mut self) {
        let Some(r) = self.session.reading.as_ref() else { return };
        let all: Vec<usize> = r.parsed.as_ref().map(|p| p.attachments.iter().filter(|a| !a.inline).map(|a| a.index).collect()).unwrap_or_default();
        self.ui.attachment_selected = Some((r.key.clone(), all));
    }
}
