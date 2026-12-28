// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: saving what's read — an attachment, all of them, a preview of one, the message (its
//! source, its headers, a PDF of it) and several messages at once. A file saved from mail is
//! marked as from the internet, and one that runs code is never saved to be opened.

use quatrelle_model::MessageKey;

use super::*;

mod msg;
pub use msg::{MsgSave, MsgSaves};

impl Session {
    /// The open message's attachment `index`, as bytes.
    pub fn attachment_bytes(&self, index: usize) -> Result<Vec<u8>, CmdError> {
        self.whole_here()?;
        let r = self.reading.as_ref().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
        // A signed or encrypted message's attachments are the ones inside it.
        let raw = self.readable_raw(&r.key).ok_or_else(|| CmdError::Failed(crate::NOT_DOWNLOADED.into()))?;
        quatrelle_mime::attachment_data(&raw, index).ok_or_else(|| CmdError::Params(format!("no attachment {index}")))
    }

    /// The open message's source (`.eml`).
    pub fn message_source(&self) -> Result<Vec<u8>, CmdError> {
        self.whole_here()?;
        let r = self.reading.as_ref().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
        self.source_of(&r.key).ok_or_else(|| CmdError::Failed(crate::NOT_DOWNLOADED.into()))
    }

    /// A message's source, when it's on this computer (an Outbox one's as it will go, one not
    /// kept here as it came while it's open).
    pub fn source_of(&self, key: &MessageKey) -> Option<Vec<u8>> {
        if key.folder == crate::session::OUTBOX {
            self.outbox_entry(key).and_then(|(a, i)| self.store.as_ref().and_then(|st| st.outbox_raw(&a, i.id)))
        } else {
            self.kept_or_held(key)
        }
    }

    /// The file a message is saved as: its subject (`message` without one), safe to write.
    pub fn message_file(&self, key: &MessageKey, ext: &str) -> String {
        let subject = self.summary(key).map(|m| m.subject.trim().to_string()).unwrap_or_default();
        let stem: String = title_filename(if subject.is_empty() { "message" } else { &subject }).chars().take(80).collect();
        format!("{stem}.{ext}")
    }

    /// A PDF handed to its viewer: written read-only in Quatrelle's own folder of what it hands
    /// over, which closing clears (a numbered folder in it while the viewer has the last one of
    /// that `name` open). Where it is.
    pub fn hand_pdf(&self, name: &str, pdf: &[u8]) -> Result<std::path::PathBuf, CmdError> {
        let dir = crate::store::scratch_dir("print").ok_or_else(|| CmdError::Failed("There's no folder to put the print preview in".into()))?;
        let path = dir.join(quatrelle_mime::sanitize_filename(&format!("{name}.pdf")));
        write_handed_copy(&path, pdf).map_err(|e| CmdError::Failed(format!("{}: {e}", path.display())))
    }

    /// The open message as a PDF, set up as the Memo style is.
    pub fn message_pdf(&self) -> Result<Vec<u8>, CmdError> {
        self.pdf_of(&self.message_doc()?)
    }

    /// The open message as it prints: subject, header, body and the names of its attachments.
    pub fn message_doc(&self) -> Result<quatrelle_print::Doc, CmdError> {
        let (mut doc, _) = self.read_work()?.make(&std::sync::atomic::AtomicBool::new(false))?;
        doc.setup = self.print_setup("memo", &doc.title);
        Ok(doc)
    }

    /// [`Session::message_doc`] to be made on any thread (its tables laid out, its pictures read).
    pub fn read_work(&self) -> Result<crate::MemosWork, CmdError> {
        self.whole_here()?;
        let r = self.reading.as_ref().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
        let m = r.parsed.as_ref().ok_or_else(|| CmdError::Disabled(crate::STILL_DOWNLOADING.into()))?;
        Ok(self.message_work(&r.key, m.clone()))
    }
}

pub(crate) fn save_attachment(s: &mut Session, v: &Value) -> CmdResult {
    let index = p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index` is required".into()))?;
    let path = p::req_str(v, "path")?;
    if p::bool(v, "open").unwrap_or(false) {
        refuse_runnable(path)?;
    }
    let data = s.attachment_bytes(index)?;
    write_file(std::path::Path::new(path), &data, p::bool(v, "open").unwrap_or(false)).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    Ok(json!({"saved": path, "bytes": data.len()}))
}

/// Write a file that came by mail or from a server, marked as come from the internet: where the
/// user said, theirs to change; or to be opened by another app (`open`), read-only, as Outlook
/// hands an attachment over. Changed there, it's saved elsewhere (the app asks where): written
/// in place, the changes would go with the folder Quatrelle clears of what it handed as it
/// closes. A copy handed before at `path` in one of Quatrelle's own folders of files handed over
/// (opened again, dragged out from there, a print preview made again) is written over; a
/// read-only file of the user's anywhere else never is.
pub(crate) fn write_file(path: &std::path::Path, data: &[u8], open: bool) -> std::io::Result<()> {
    let handed = path.parent().is_some_and(crate::store::handed_folder);
    if handed && std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.permissions().readonly()) {
        read_only(path, false)?;
    }
    std::fs::write(path, data)?;
    mark_from_internet(path);
    if open {
        read_only(path, true)?;
    }
    Ok(())
}

/// Most numbered folders a file handed again is tried in, while the app it was handed to still
/// has the last one open (Windows won't write over it).
const HANDED_COPIES: usize = 20;

/// `data` handed to another app at `path`, read-only ([`write_file`]). Where that app still has
/// the last one open there, in a numbered folder beside it under the same name (made for the
/// occasion, the user's alone), only in Quatrelle's own folders of files handed over: a print
/// preview made while the viewer has the last. What's written is made once, whatever the tries.
/// Where it went.
fn write_handed_copy(path: &std::path::Path, data: &[u8]) -> std::io::Result<std::path::PathBuf> {
    let mut last = match write_file(path, data, true) {
        Ok(()) => return Ok(path.to_path_buf()),
        Err(e) => e,
    };
    let (Some(dir), Some(name)) = (path.parent().filter(|d| crate::store::handed_folder(d)), path.file_name()) else { return Err(last) };
    for n in 1..HANDED_COPIES {
        // One there already doesn't stop the next try.
        let sub = dir.join(n.to_string());
        if !sub.is_dir() && std::fs::create_dir_all(&sub).is_err() {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o700)).ok();
        }
        let at = sub.join(name);
        match write_file(&at, data, true) {
            Ok(()) => return Ok(at),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// `path` made read-only (`on`) or the user's to change again: on Unix, the user's to read
/// alone, or to read and write.
fn read_only(path: &std::path::Path, on: bool) -> std::io::Result<()> {
    let mut perms = std::fs::metadata(path)?.permissions();
    #[cfg(unix)]
    std::os::unix::fs::PermissionsExt::set_mode(&mut perms, if on { 0o400 } else { 0o600 });
    #[cfg(not(unix))]
    perms.set_readonly(on);
    std::fs::set_permissions(path, perms)
}

/// A file saved at `path` to be opened by another app: refused when it could run a program (a
/// program, script or shortcut opened from a message would run: never handed on).
pub(crate) fn refuse_runnable(path: &str) -> Result<(), CmdError> {
    let name = std::path::Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
    if quatrelle_mime::runs_code(&name) {
        return Err(CmdError::Disabled(format!("{name} could run a program, so it isn't opened from here; save it and check it first")));
    }
    Ok(())
}

/// Windows' mark that a file came from the internet (its `Zone.Identifier` stream, zone 3), as
/// browsers and mail programs add: SmartScreen checks a program before it runs, and Office opens
/// the file in Protected View. Best effort; nothing elsewhere.
pub(crate) fn mark_from_internet(path: &std::path::Path) {
    if cfg!(windows) {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(
            stream,
            "[ZoneTransfer]
ZoneId=3
",
        );
    }
}

/// Save every attachment (not the pictures inside the text) into a folder; names that are
/// taken get a number.
pub(crate) fn save_all_attachments(s: &mut Session, v: &Value) -> CmdResult {
    let dir = std::path::PathBuf::from(p::req_str(v, "dir")?);
    if !dir.is_dir() {
        return Err(CmdError::Params(format!("{} is not a folder", dir.display())));
    }
    s.whole_here()?;
    let r = s.reading.as_ref().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
    let parsed = r.parsed.as_ref().ok_or_else(|| CmdError::Disabled(crate::STILL_DOWNLOADING.into()))?;
    let raw = s.readable_raw(&r.key).ok_or_else(|| CmdError::Failed(crate::NOT_DOWNLOADED.into()))?;
    // Only some of them, when asked (the ones selected).
    let only: Option<Vec<u64>> = v.get("indices").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).take(10_000).collect());
    let mut saved = Vec::new();
    for a in parsed.attachments.iter().filter(|a| !a.inline && only.as_ref().is_none_or(|o| o.contains(&(a.index as u64)))) {
        let Some(data) = quatrelle_mime::attachment_data(&raw, a.index) else { continue };
        saved.push(save_beside(&dir, &a.name, &data)?);
    }
    Ok(json!({"saved": saved}))
}

/// Highest number a saved file's name is given when the name is taken (`name (999).txt`).
const NUMBERED_MAX: u32 = 999;

/// `data` saved in `dir` as `name` (made safe), or with a number when that's taken; refused when
/// every number is taken too, so that no file there is written over.
fn save_beside(dir: &std::path::Path, name: &str, data: &[u8]) -> Result<String, CmdError> {
    let name = sanitize_filename(name);
    let (stem, ext) = name.rsplit_once('.').map_or((name.clone(), String::new()), |(s, e)| (s.to_string(), format!(".{e}")));
    let path = std::iter::once(dir.join(&name))
        .chain((2..=NUMBERED_MAX).map(|n| dir.join(format!("{stem} ({n}){ext}"))))
        .find(|p| !p.exists())
        .ok_or_else(|| CmdError::Failed(format!("{}: {name} and every numbered copy up to ({NUMBERED_MAX}) are there already", dir.display())))?;
    std::fs::write(&path, data).map_err(|e| CmdError::Failed(format!("{}: {e}", path.display())))?;
    mark_from_internet(&path);
    Ok(path.to_string_lossy().to_string())
}

/// An attachment as text, for previewing (`message` kind: an attached email, parsed).
pub(crate) fn preview_attachment(s: &mut Session, v: &Value) -> CmdResult {
    let index = p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index` is required".into()))?;
    s.whole_here()?;
    let r = s.reading.as_ref().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
    let parsed = r.parsed.as_ref().ok_or_else(|| CmdError::Disabled(crate::STILL_DOWNLOADING.into()))?;
    let a = parsed.attachments.iter().find(|a| a.index == index).ok_or_else(|| CmdError::Params(format!("no attachment {index}")))?;
    let kind = quatrelle_mime::text_preview_kind(&a.mime, &a.name).ok_or_else(|| CmdError::Failed(format!("{} can't be shown as text", a.name)))?;
    let raw = s.readable_raw(&r.key).ok_or_else(|| CmdError::Failed(crate::NOT_DOWNLOADED.into()))?;
    let unreadable = || CmdError::Failed("the attachment can't be read".into());
    if kind == "message" {
        let data = quatrelle_mime::attachment_data(&raw, index).ok_or_else(unreadable)?;
        let m = quatrelle_mime::parse(&data).ok_or_else(|| CmdError::Failed("the attached message can't be read".into()))?;
        let name = a.name.clone();
        let warning = s.sender_warning(&m.from);
        return Ok(json!({
            "kind": "message", "name": name, "subject": m.subject, "from": m.from.to_string(), "to": quatrelle_model::addr::format_list(&m.to),
            "date": m.date, "text": m.text, "warning": warning,
        }));
    }
    // Read in the charset the file names (its saved bytes are as they came); at most 512 KB, cut
    // on a character boundary.
    const MAX: usize = 512 << 10;
    let mut text = quatrelle_mime::attachment_text(&raw, index).ok_or_else(unreadable)?;
    let truncated = text.len() > MAX;
    if truncated {
        let cut = (0..=MAX).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
        text.truncate(cut);
    }
    Ok(json!({"kind": "text", "name": a.name, "text": text, "truncated": truncated}))
}

/// A message's source saved as an `.eml` file, less what Quatrelle notes in it for itself: where
/// it went, and how many bytes it is.
pub(crate) fn save_eml(path: &std::path::Path, numbered: bool, raw: &[u8]) -> Result<(std::path::PathBuf, usize), CmdError> {
    let raw = quatrelle_mime::without_own_fields(raw);
    let at = crate::store::save_file(path, numbered, &raw).map_err(|e| CmdError::Failed(format!("{}: {e}", path.display())))?;
    Ok((at, raw.len()))
}

/// The open message's source, as an `.eml` file; or, named so, an Outlook message file ([`msg`]).
pub(crate) fn save_message(s: &mut Session, v: &Value) -> CmdResult {
    let path = p::req_str(v, "path")?;
    let raw = s.message_source()?;
    if msg::wanted(v, Some(path))?
        && let Some(key) = s.reading.as_ref().map(|r| r.key.clone())
    {
        return msg::save_one(s, &key, raw, path);
    }
    let (_, bytes) = save_eml(std::path::Path::new(path), false, &raw)?;
    Ok(json!({"saved": path, "bytes": bytes}))
}

/// The open message's Internet headers, as its source carries them: who really sent it, the
/// servers it passed through, what they checked (Outlook shows them in a message's Properties).
pub(crate) fn message_headers(s: &mut Session, _: &Value) -> CmdResult {
    let raw = s.message_source()?;
    // Up to the blank line that ends them (a source without one is all header).
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").or_else(|| raw.windows(2).position(|w| w == b"\n\n")).unwrap_or(raw.len());
    // At most 256 KB (a header that long is a broken message, not one to read).
    const MAX: usize = 256 << 10;
    let head = raw.get(..end.min(MAX)).unwrap_or(&raw);
    let text = String::from_utf8_lossy(head).replace("\r\n", "\n");
    Ok(json!({"kind": "headers", "text": text, "truncated": end > MAX}))
}

/// The messages selected, as `.eml` files, as Outlook's Save As from the list: one to `path`, or
/// each in `dir` under its subject (a name taken already gets a number). Those not on this
/// computer are counted, not saved. Or as Outlook message files ([`msg`]).
pub(crate) fn save_messages(s: &mut Session, v: &Value) -> CmdResult {
    let keys: Vec<MessageKey> = match v.get("keys").and_then(Value::as_array) {
        Some(list) => list.iter().filter_map(|k| k.as_str().and_then(MessageKey::from_id)).collect(),
        None => s.own_messages(),
    };
    if keys.is_empty() {
        return Err(CmdError::Disabled("select messages first".into()));
    }
    if let Some(path) = p::str(v, "path") {
        let [key] = keys.as_slice() else { return Err(CmdError::Params("`path` is for one message; `dir` for several".into())) };
        let raw = s.source_of(key).ok_or_else(|| CmdError::Failed(crate::NOT_DOWNLOADED.into()))?;
        if msg::wanted(v, Some(path))? {
            return msg::save_one(s, key, raw, path);
        }
        save_eml(std::path::Path::new(path), false, &raw)?;
        return Ok(json!({"saved": [path], "missing": 0}));
    }
    if msg::wanted(v, None)? {
        return msg::save_many(s, &keys, p::req_str(v, "dir")?);
    }
    let dir = std::path::PathBuf::from(p::req_str(v, "dir")?);
    let (mut saved, mut missing) = (Vec::new(), 0usize);
    for key in &keys {
        let Some(raw) = s.source_of(key) else {
            missing += 1;
            continue;
        };
        let (path, _) = save_eml(&dir.join(s.message_file(key, "eml")), true, &raw)?;
        saved.push(path.to_string_lossy().to_string());
    }
    Ok(json!({"saved": saved, "missing": missing}))
}

/// The open message as a PDF ([`Session::save_as_pdf`]).
pub(crate) fn export_pdf(s: &mut Session, v: &Value) -> CmdResult {
    let work = s.read_work()?;
    s.save_as_pdf(work, v)
}

/// A PDF made written at `path`. `handed`: the file is handed to a viewer to be looked over, not
/// saved by the user: written read-only and marked as from the internet, like an attachment
/// opened; where the viewer still has the last one open, beside it ([`write_handed_copy`]).
/// Without it, the file is the user's to change (Save as PDF). `saved`: where it went.
pub fn save_pdf(path: &std::path::Path, pdf: &[u8], handed: bool) -> CmdResult {
    let failed = |e: std::io::Error| CmdError::Failed(format!("{}: {e}", path.display()));
    let saved = if handed {
        write_handed_copy(path, pdf).map_err(failed)?
    } else {
        std::fs::write(path, pdf).map_err(failed)?;
        path.to_path_buf()
    };
    Ok(json!({"saved": saved.to_string_lossy(), "bytes": pdf.len()}))
}
