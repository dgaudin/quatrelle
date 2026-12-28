// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The command registry: every user-visible action, by id.
//!
//! Shortcuts follow the ones mail users already know: Ctrl+N new, Ctrl+R reply, Ctrl+Shift+R
//! reply all, Ctrl+F forward, Ctrl+Q / Ctrl+U read / unread, Insert flag, Delete, Backspace
//! archive, Ctrl+Shift+V move, F9 send/receive, Ctrl+Enter send.

use quatrelle_mime::{OutAttachment, ReplyMode, mime_from_name, sanitize_filename, title_filename};
use quatrelle_model::{AccountConfig, Flag, FolderRole, Security, ServerConfig};
use serde_json::{Value, json};

use crate::session::{ListFilter, MoveTarget, ReadingPane, RulesScope, SearchScope, View, parse_key};
use crate::{CmdError, CmdResult, CommandSpec, Registry, Session, p, parse_local};
use crate::{JunkLevel, JunkList};

fn has_selection(s: &Session) -> Option<&'static str> {
    if s.selection.is_empty() { Some("no message selected") } else { None }
}

/// Mail selected that may be moved, deleted or filed away: not any of it in the online archive.
fn can_change_mail(s: &Session) -> Option<&'static str> {
    has_selection(s).or_else(|| s.selection_read_only().then_some(crate::ARCHIVE_READ_ONLY))
}

/// Mail selected that may be copied to a folder: the online archive's too, not what waits in the
/// Outbox.
fn can_copy_mail(s: &Session) -> Option<&'static str> {
    has_selection(s)
        .or_else(|| s.selection.iter().any(|k| k.folder == crate::session::OUTBOX).then_some(quatrelle_model::job::transfer::TRANSFER_OUTBOX))
}

/// A Quick Step run from its place in the ribbon: off when it moves mail the archive holds.
fn step_enabled<const I: usize>(s: &Session) -> Option<&'static str> {
    has_selection(s).or_else(|| s.prefs.quick_steps.get(I).is_some_and(|q| s.quick_step_refused(&q.actions)).then_some(crate::ARCHIVE_READ_ONLY))
}

fn has_reading(s: &Session) -> Option<&'static str> {
    match &s.reading {
        // (One being got ready is, once the command runs: `Session::run` finishes it first.)
        Some(r) if r.parsed.is_some() || s.body_waiting(&r.key) => None,
        Some(_) => Some(crate::STILL_DOWNLOADING),
        None => Some("open a message first"),
    }
}

/// Commands that only move about the list (or open another message) or change the list or the
/// view without acting on the open message (a search typed, a filter, the sort, a draft typed
/// in): they leave its body being got ready on another thread, where every other command waits
/// for it (from upstream 0995a69 and 4895be7).
pub(crate) fn leaves_body_waiting(id: &str) -> bool {
    matches!(
        id,
        "list.open"
            | "list.select"
            | "list.selectRange"
            | "list.selectAll"
            | "list.selectNone"
            | "list.next"
            | "list.prev"
            | "list.nextUnread"
            | "list.prevUnread"
            | "folderPane.next"
            | "folderPane.prev"
            | "folderPane.toggle"
            | "reading.scrollDown"
            | "reading.scrollUp"
            | "help.keys"
            | "list.first"
            | "list.last"
            | "list.pageDown"
            | "list.pageUp"
            | "folder.open"
            | "folder.unified"
            | "folder.inbox"
            | "list.filter"
            | "list.focusTab"
            | "message.reveal"
            | "list.messages"
            | "search.run"
            | "search.advanced"
            | "view.nextPane"
            | "view.previousPane"
            | "view.keyTips"
            | "search.more"
            | "search.clear"
            | "view.arrange"
            | "view.reverseSort"
            | "view.folderPane"
            | "compose.update"
            | "mail.readPolicy"
    ) || id.starts_with("list.extend")
        // Teams is the worker's: nothing of the mail is read or changed.
        || id.starts_with("teams.")
}

/// Commands that don't finish the local accounts' marks still being written on another thread
/// (`session/changing/marks.rs`): moving about the list (which marks what it opens) and marking.
/// Every other command reads and writes the lists after them.
pub(crate) fn leaves_marks_waiting(id: &str) -> bool {
    leaves_body_waiting(id) || matches!(id, "mail.markRead" | "mail.markUnread" | "mail.toggleRead" | "mail.flag")
}

/// Whether a command is one of the saved views' own (`cmd/view/views.rs`), which sets the views
/// itself: any other's change to what a view sets is kept in the view shown
/// ([`crate::session::Session::keep_views`]).
pub(crate) fn manages_views(id: &str) -> bool {
    matches!(id, "view.views" | "view.apply" | "view.saveAs" | "view.renameView" | "view.deleteView" | "view.reset")
}

/// Whether a command can change what the To-Do List and the reminders read (the mail, the
/// tasks, the folders, the accounts): the view-only ones — moving about, looking, searching,
/// opening a message to read it — don't, so the mail stamp, and with it the memoized lists,
/// stays put across them and the frames after them rebuild nothing. Anything doubtful counts:
/// a stamp that moves too often only costs a rebuild, one that doesn't move shows stale lists.
pub(crate) fn changes_mail(id: &str) -> bool {
    const CONTENT: &[&str] = &[
        "mail.",
        "task.",
        "taskList.",
        "folder.",
        "archive.",
        "junk.",
        "category.",
        "outbox.",
        "account.",
        "invite.",
        "edit.undo",
        "reminders.dismiss",
        "reminders.snooze",
        "list.open",
    ];
    id != "mail.tracking" && CONTENT.iter().any(|p| id.starts_with(p))
}

/// The message being read has voting buttons.
fn has_voting(s: &Session) -> Option<&'static str> {
    match &s.reading {
        Some(r) if s.summary(&r.key).is_some_and(|m| !m.voting.is_empty()) => None,
        Some(_) => Some("this message has no voting buttons"),
        None => Some("open a message first"),
    }
}

fn vote(s: &mut Session, v: &Value) -> CmdResult {
    let key = match v.get("key") {
        Some(_) => parse_key(v).ok_or_else(|| CmdError::Params("`key` isn't a message".into()))?,
        None => s.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open a message first".into()))?,
    };
    s.vote(&key, p::req_str(v, "choice")?)
}

fn tracking(s: &mut Session, v: &Value) -> CmdResult {
    let key = match v.get("key") {
        Some(_) => parse_key(v).ok_or_else(|| CmdError::Params("`key` isn't a message".into()))?,
        None => s.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open a message first".into()))?,
    };
    s.tracking_asked(&key)
}

fn has_compose(s: &Session) -> Option<&'static str> {
    if s.compose.is_some() { None } else { Some("no message is being written") }
}

/// A message being written, from an account that can send it, whose links and copies from
/// Nextcloud have come.
fn can_send_compose(s: &Session) -> Option<&'static str> {
    has_compose(s).or_else(|| s.compose.as_ref().and_then(|c| s.cloud_busy(c))).or_else(|| s.compose_send_block().map(crate::SendBlock::reason))
}

fn has_account(s: &Session) -> Option<&'static str> {
    if s.accounts.is_empty() { Some("add an account first") } else { None }
}

/// Connecting needs an account, and not working offline.
fn can_connect(s: &Session) -> Option<&'static str> {
    has_account(s).or(if s.prefs.work_offline { Some("working offline") } else { None })
}

mod accounts;
mod compose;
pub use compose::ATTACH_MAX;
pub(crate) use compose::{compose_size, write_file};
mod files;
pub use crate::session::pim::{MAX_FILE_CARDS, MAX_FILE_EVENTS};
pub use compose::{MsgSave, MsgSaves, save_pdf};
pub use files::is_message_file;
pub(crate) use files::message_preview;
pub use pim::{CalStyle, FilesWork, MemosWork, PdfAsked, PdfMaker, PrintFile, PrintFileIs, PrintPicture, PrintTypeface, all_there};
pub(crate) use pim::{meeting_given, rule_given};
pub(crate) use teams::{
    access as meeting_access_given, addresses as addresses_given, meeting_named, outgoing_param as outgoing_given, parts as message_parts,
    typed as message_typed,
};
mod home;
mod kept_files;
mod navigation;
mod people;
mod pgp;
mod pim;
mod policy;
mod scheduling;
mod security;
mod tasks;
mod teams;
mod view;
mod webex;

/// Every command, in the order the CLI lists them: the Home tab's first, accounts' last.
/// The UI puts a pasted picture where the caret is.
pub use compose::insert_picture_at;
/// And a mail merge's field.
pub(crate) use compose::insert_text_at;

pub fn registry() -> Registry {
    let mut all = Vec::new();
    all.extend(home::commands());
    all.extend(navigation::commands());
    all.extend(policy::commands());
    all.extend(compose::commands());
    all.extend(people::commands());
    all.extend(view::commands());
    all.extend(pim::commands());
    all.extend(scheduling::commands());
    all.extend(files::commands());
    all.extend(kept_files::commands());
    all.extend(security::commands());
    all.extend(pgp::commands());
    all.extend(tasks::commands());
    all.extend(accounts::commands());
    all.extend(webex::commands());
    all.extend(teams::commands());
    Registry::new(all)
}

/// `account` from the params, else the account of the folder on screen.
fn account_param(s: &Session, v: &Value) -> Result<String, CmdError> {
    match p::str(v, "account") {
        Some(a) if s.account(a).is_some() => Ok(a.to_string()),
        Some(a) => Err(CmdError::Params(format!("no account `{a}`"))),
        None => s.current_account().map(|a| a.config.id.clone()).ok_or_else(|| CmdError::Disabled("add an account first".into())),
    }
}

fn key_param(s: &Session, v: &Value) -> Result<quatrelle_model::MessageKey, CmdError> {
    let k = parse_key(v).ok_or_else(|| CmdError::Params("`key` is required (account:validity:uid:folder)".into()))?;
    if s.summary(&k).is_none() {
        return Err(CmdError::Params(format!("`{}` is not in the list", k.to_id())));
    }
    Ok(k)
}

/// A file's bytes, refused when it's bigger than `max` (read no further than that).
pub(crate) fn read_capped(path: &str, max: u64) -> Result<Vec<u8>, CmdError> {
    use std::io::Read;
    // Only a plain file: a device (`/dev/zero`) reads forever and a pipe blocks on opening,
    // whatever size they report.
    match std::fs::metadata(path) {
        Err(e) => return Err(CmdError::Failed(format!("{path}: {e}"))),
        Ok(m) if !m.is_file() => return Err(CmdError::Params(format!("{path} isn't a file"))),
        Ok(m) if m.len() > max => return Err(CmdError::Params(format!("{path} is too big"))),
        Ok(_) => {}
    }
    let f = std::fs::File::open(path).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    let mut bytes = Vec::new();
    f.take(max.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    if bytes.len() as u64 > max {
        return Err(CmdError::Params(format!("{path} is too big")));
    }
    Ok(bytes)
}

/// The size of the file at `path`, refused when it isn't a plain file: a device (`/dev/zero`)
/// reads forever and a pipe blocks on opening, whatever size they report.
pub(crate) fn plain_file_size(path: &str) -> Result<u64, CmdError> {
    match std::fs::metadata(path) {
        Err(e) => Err(CmdError::Failed(format!("{path}: {e}"))),
        Ok(m) if !m.is_file() => Err(CmdError::Params(format!("{path} isn't a file"))),
        Ok(m) => Ok(m.len()),
    }
}

/// The file at `path` opened to read (after [`plain_file_size`]).
pub(crate) fn open_file(path: &str) -> Result<std::fs::File, CmdError> {
    std::fs::File::open(path).map_err(|e| CmdError::Failed(format!("{path}: {e}")))
}

/// The rest of `f` after `bytes`, refused with `too_big` once there's more than `max` in all.
pub(crate) fn read_more(
    path: &str,
    f: impl std::io::Read,
    mut bytes: Vec<u8>,
    max: u64,
    too_big: impl Fn() -> CmdError,
) -> Result<Vec<u8>, CmdError> {
    use std::io::Read;
    let room = max.saturating_add(1).saturating_sub(bytes.len() as u64);
    f.take(room).read_to_end(&mut bytes).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    if bytes.len() as u64 > max {
        return Err(too_big());
    }
    Ok(bytes)
}

fn compose_replace_text(s: &mut Session, v: &Value) -> CmdResult {
    let from = p::i64(v, "from").ok_or_else(|| CmdError::Params("`from` is required".into()))?;
    let to = p::i64(v, "to").ok_or_else(|| CmdError::Params("`to` is required".into()))?;
    let (from, to) = (usize::try_from(from), usize::try_from(to));
    let (Ok(from), Ok(to)) = (from, to) else {
        return Err(CmdError::Params("`from` and `to` are byte offsets".into()));
    };
    let text = p::req_str(v, "text")?;
    let field = p::str(v, "field").unwrap_or("body");
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    match field {
        "body" => {
            c.replace_text(from, to, text)?;
            Ok(json!({"body": c.body}))
        }
        "subject" => {
            c.replace_subject(from, to, text)?;
            Ok(json!({"subject": c.subject}))
        }
        other => Err(CmdError::Params(format!("there's no field `{other}`"))),
    }
}
