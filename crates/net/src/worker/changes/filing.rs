// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Message files put into a folder (issue #38), as Outlook takes `.msg` files dropped on one:
//! `.eml` files as they are, Outlook's `.msg` made standard messages, each filed as mail received
//! and read; a `.msg` read to be shown, as a mail file opened with Quatrelle; and messages saved
//! as `.msg` files.

use std::path::{Path, PathBuf};

use quatrelle_model::{Flags, MsgFile};

use super::*;

/// The most files taken at once.
const MAX_FILES: usize = 500;

/// A message file read as a standard message: an Outlook `.msg` made one, else the file as it is
/// when it reads as a message.
pub(crate) fn read_message_file(path: &str) -> std::result::Result<Vec<u8>, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > u64::try_from(crate::msg::MAX_FILE).unwrap_or(u64::MAX) {
        return Err("too big to be a message".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if crate::msg::is_compound_file(&bytes) {
        return crate::msg::to_mime(&bytes);
    }
    // A message has a header: a field before its first blank line.
    let head = bytes.split(|b| *b == b'\n').next().unwrap_or_default();
    let field = head.iter().position(|b| *b == b':').is_some_and(|i| i > 0 && head[..i].iter().all(|b| b.is_ascii_graphic()));
    if !field || quatrelle_mime::parse(&bytes).is_none() {
        return Err("not a message".into());
    }
    Ok(bytes)
}

/// A file's name, for saying which one couldn't go in.
pub(crate) fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

/// Read each file, and put the messages in with `put`: how many went in, and those that didn't.
fn file_each(paths: &[String], mut put: impl FnMut(&[u8]) -> Result<()>) -> (usize, Vec<(String, String)>) {
    let (mut added, mut failed) = (0usize, Vec::new());
    for path in paths.iter().take(MAX_FILES) {
        match read_message_file(path) {
            Ok(raw) => match put(&raw) {
                Ok(()) => added += 1,
                Err(e) => failed.push((file_name(path), e.to_string())),
            },
            Err(e) => failed.push((file_name(path), e)),
        }
    }
    (added, failed)
}

/// Into a folder of an account on this computer (no server): on the pool's thread for changes,
/// with the others made there.
pub(crate) fn file_here(store: &Store, sink: &Sink, account: &str, folder: &str, paths: &[String]) {
    let flags = Flags { seen: true, ..Default::default() };
    let (added, failed) = file_each(paths, |raw| crate::pop::file_locally(store, account, folder, raw, flags.clone(), now()).map(|_| ()));
    if added > 0 {
        sink.emit(Event::FolderChanged { account: account.to_string(), folder: folder.to_string() });
    }
    sink.emit(Event::MessagesFiled { account: account.to_string(), folder: folder.to_string(), added, failed });
}

impl Pool {
    /// A message file read on a thread of its own, answered by [`Event::MessageFileRead`].
    pub(crate) fn read_message_file(&self, path: String) {
        let sink = self.sink.clone();
        let spawned = std::thread::Builder::new().name("mail-message-file".into()).spawn({
            let path = path.clone();
            move || {
                let raw = read_message_file(&path);
                sink.emit(Event::MessageFileRead { path, raw });
            }
        });
        if let Err(e) = spawned {
            self.sink.emit(Event::MessageFileRead { path, raw: Err(e.to_string()) });
        }
    }
}

/// The highest number a file is given when its name is taken (`Plans (999).msg`).
const MOST_NUMBERED: usize = 999;
/// The longest name given to a numbered file, before its number, in bytes: a folder takes 255.
const LONGEST_STEM: usize = 240;

/// `bytes` in a file at `path`, or where `numbered` says so in the first of `name.msg`,
/// `name (2).msg`… that isn't there: where. As an `.eml` is saved: in the file itself, which keeps
/// who may read it, and a read-only one is refused. A new file that couldn't be written whole goes.
fn write_msg(path: &Path, numbered: bool, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let new = |at: &Path| std::fs::OpenOptions::new().write(true).create_new(true).open(at);
    let whole = |mut file: std::fs::File, at: PathBuf| match std::io::Write::write_all(&mut file, bytes) {
        Ok(()) => Ok(at),
        Err(e) => {
            drop(file);
            let _ = std::fs::remove_file(&at);
            Err(e)
        }
    };
    if !numbered {
        return match new(path) {
            Ok(file) => whole(file, path.to_path_buf()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => std::fs::write(path, bytes).map(|()| path.to_path_buf()),
            Err(e) => Err(e),
        };
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = (0..=LONGEST_STEM.min(stem.len())).rev().find(|i| stem.is_char_boundary(*i)).unwrap_or(0);
    let stem = stem.get(..end).unwrap_or_default();
    for n in 1..=MOST_NUMBERED {
        let at = path.with_file_name(if n == 1 { format!("{stem}.msg") } else { format!("{stem} ({n}).msg") });
        match new(&at) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
            Ok(file) => return whole(file, at),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

impl Pool {
    /// Messages written as Outlook message files on a thread of its own, answered once by
    /// [`Event::MsgSaved`]. It is waited for a moment as Quatrelle closes, and stops between two.
    pub(crate) fn save_msg(&self, ask: u64, files: Vec<MsgFile>, marks: quatrelle_model::organize::ExportMarks) {
        let (sink, store, closing) = (self.sink.clone(), self.store.clone(), self.ending.begun.clone());
        let spawned = std::thread::Builder::new().name("mail-save-msg".into()).spawn(move || {
            let (mut saved, mut failed) = (Vec::new(), Vec::new());
            for f in files {
                if closing.load(Ordering::SeqCst) {
                    failed.push(format!("{}: Quatrelle closed before it was saved", f.path));
                    continue;
                }
                let raw = f.raw.or_else(|| store.read_body(&f.summary.key)).ok_or_else(|| "the message isn't downloaded".to_string());
                let made = raw.and_then(|raw| crate::pst_export::message_file(&store, &f.summary, f.role, &marks, &raw));
                match made.and_then(|bytes| write_msg(Path::new(&f.path), f.numbered, &bytes).map_err(|e| format!("{}: {e}", f.path))) {
                    Ok(at) => saved.push(at.to_string_lossy().into_owned()),
                    Err(e) => failed.push(e),
                }
            }
            sink.emit(Event::MsgSaved { ask, saved, failed });
        });
        match spawned {
            Ok(t) => self.ending.add(t),
            Err(e) => self.sink.emit(Event::MsgSaved { ask, saved: Vec::new(), failed: vec![e.to_string()] }),
        }
    }
}

impl Worker {
    /// Into a folder of the account's server, each as received and read; the folder read again.
    pub(super) fn file_messages(&mut self, folder: String, paths: Vec<String>) {
        if self.conn.is_none()
            && let Err(e) = self.connect()
        {
            let failed = paths.iter().map(|p| (file_name(p), e.to_string())).collect();
            self.sink.emit(Event::MessagesFiled { account: self.id(), folder, added: 0, failed });
            return;
        }
        let (store, account) = (self.store.clone(), self.id());
        let (added, failed) = {
            let jstate = &self.jstate;
            let conn = &mut self.conn;
            file_each(&paths, |raw| match conn.as_mut() {
                Some(Conn::Imap(c)) => c.append(&folder, "\\Seen", raw).map(|_| ()),
                Some(Conn::Jmap(c)) => jmap::append(c, jstate, &folder, raw, &["$seen"]).map(|_| ()),
                // Exchange: both take it as received and read (not a draft).
                Some(Conn::Ews(c)) => c.create_received(raw, jstate.mailbox(&folder)?).map(|_| ()),
                Some(Conn::Graph(c)) => crate::graph::append_received(c, jstate, &folder, raw).map(|_| ()),
                Some(Conn::Pop) => {
                    let flags = Flags { seen: true, ..Default::default() };
                    crate::pop::file_locally(&store, &account, &folder, raw, flags, now()).map(|_| ())
                }
                None => Err(NetError::Closed("not connected".into())),
            })
        };
        if added > 0 {
            if matches!(self.conn, Some(Conn::Pop)) {
                self.sink.emit(Event::FolderChanged { account: self.id(), folder: folder.clone() });
            } else {
                self.sync_one(&folder);
            }
        }
        self.sink.emit(Event::MessagesFiled { account: self.id(), folder, added, failed });
    }
}

#[cfg(test)]
mod tests;
