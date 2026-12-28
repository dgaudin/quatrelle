// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: messages saved as Outlook message files (`.msg`). The network layer makes them, on a
//! thread of its own ([`Job::SaveMsg`]): the command answers `pending`, and what came of it is
//! kept in [`MsgSaves`] once it's told.

use quatrelle_model::{Job, MsgFile, Summary};

use super::*;

/// The saves asked for that aren't over, and those just over.
#[derive(Clone, Debug, Default)]
pub struct MsgSaves {
    number: u64,
    /// The one the command run last asked for.
    pub asked: Option<u64>,
    pub pending: Vec<MsgSave>,
    /// Over, for the window (or an agent) to be told: it takes them.
    pub done: Vec<MsgSave>,
}

/// Messages asked to be saved as `.msg` files, and what came of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MsgSave {
    pub ask: u64,
    /// The file asked for, or the folder for several.
    pub to: String,
    pub folder: bool,
    /// How many weren't on this computer.
    pub missing: usize,
    /// The files there are.
    pub saved: Vec<String>,
    /// What isn't there, and why.
    pub failed: Vec<String>,
}

impl MsgSave {
    /// What the command that asked for it answers once it's over: an error when nothing was saved.
    pub fn answer(&self) -> Result<Value, String> {
        match self.failed.first() {
            Some(e) if self.saved.is_empty() => Err(e.clone()),
            _ => Ok(json!({"saved": self.saved, "missing": self.missing, "failed": self.failed})),
        }
    }
}

/// Whether a save asked with `v` at `path` is to be a `.msg`: as its `format` says, else its name.
pub(super) fn wanted(v: &Value, path: Option<&str>) -> Result<bool, CmdError> {
    match p::str(v, "format") {
        Some("msg") => Ok(true),
        Some("eml") => Ok(false),
        Some(_) => Err(CmdError::Params("`format` is \"eml\" or \"msg\"".into())),
        None => Ok(path.is_some_and(|p| std::path::Path::new(p).extension().is_some_and(|e| e.eq_ignore_ascii_case("msg")))),
    }
}

/// Save the message `key`, whose source is `raw`, at `path`, as the user named it.
pub(super) fn save_one(s: &mut Session, key: &MessageKey, raw: Vec<u8>, path: &str) -> CmdResult {
    let file = file_of(s, key, Some(raw), path.to_string(), false);
    ask(s, MsgSave { to: path.to_string(), ..Default::default() }, vec![file])
}

/// Save the messages `keys` in the folder `dir`, each under its subject.
pub(super) fn save_many(s: &mut Session, keys: &[MessageKey], dir: &str) -> CmdResult {
    let mut save = MsgSave { to: dir.to_string(), folder: true, ..Default::default() };
    let mut files = Vec::new();
    for key in keys {
        // What the cache keeps is read as it is written: many big ones aren't held at once.
        let kept = s.store.as_ref().is_some_and(|st| st.has_body(key));
        let raw = if kept { None } else { s.source_of(key) };
        if !kept && raw.is_none() {
            save.missing += 1;
            continue;
        }
        let path = std::path::Path::new(dir).join(s.message_file(key, "msg"));
        files.push(file_of(s, key, raw, path.to_string_lossy().into_owned(), true));
    }
    if files.is_empty() {
        return Ok(json!({"saved": [], "missing": save.missing}));
    }
    ask(s, save, files)
}

fn file_of(s: &mut Session, key: &MessageKey, raw: Option<Vec<u8>>, path: String, numbered: bool) -> MsgFile {
    let role = s.folder(&key.account, &key.folder).map(|f| f.role).unwrap_or_default();
    // Not in a list (a message file opened, one of the Outbox): read, nothing else known of it.
    let summary = s.summary_where(key).map(|m| (*m).clone()).unwrap_or_else(|| {
        let mut m = Summary { key: key.clone(), ..Default::default() };
        m.flags.seen = true;
        m
    });
    MsgFile { summary, role, raw, path, numbered }
}

fn ask(s: &mut Session, mut save: MsgSave, files: Vec<MsgFile>) -> CmdResult {
    let ask = s.msgs.number.wrapping_add(1);
    save.ask = ask;
    let missing = save.missing;
    (s.msgs.number, s.msgs.asked) = (ask, Some(ask));
    s.msgs.pending.push(save);
    let marks = s.export_marks();
    s.push_job(Job::SaveMsg { ask, files, marks });
    Ok(json!({"pending": true, "missing": missing}))
}

impl Session {
    /// The save `ask` is over: the files there are, and what isn't there and why.
    pub(crate) fn msg_saved(&mut self, ask: u64, saved: Vec<String>, failed: Vec<String>) {
        if let Some(at) = self.msgs.pending.iter().position(|m| m.ask == ask) {
            let save = self.msgs.pending.remove(at);
            self.msgs.done.push(MsgSave { saved, failed, ..save });
        }
    }
}
