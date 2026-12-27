// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: mail moved between two mailboxes (the account's own and one opened here, or two opened
//! here) when the server won't move it there itself: grommunio never does ("move/copy between
//! stores is not supported"), and an Exchange server may refuse too (`ErrorCrossMailboxMoveCopy`).
//! Each message is then read where it is, filed in the other mailbox as mail received, found
//! there and checked, and only then removed where it was: at every moment one of them at least
//! is on the server. A copy that can't be checked is taken away again and the message stays
//! where it was; an original that can't be removed leaves both (one too many, never none).

use quatrelle_model::job::transfer::{TransferMarks, plain_message_id};

use super::*;
use crate::jmap::Found;

/// The most copies of one message (by its Message-ID) a folder is looked through for.
pub const COPIES_LOOKED_AT: usize = 100;

/// Whether a `MoveItem` answer for one item is the server's refusal to move it into another mailbox.
pub(super) fn crosses(m: &El) -> bool {
    m.attr("ResponseClass") == Some("Error") && m.text_of("ResponseCode").map(str::trim) == Some("ErrorCrossMailboxMoveCopy")
}

/// Whether a `MoveItem` answer for one item says it's gone already (a rule, another client).
pub(super) fn gone(m: &El) -> bool {
    m.attr("ResponseClass") == Some("Error") && m.text_of("ResponseCode").map(str::trim) == Some("ErrorItemNotFound")
}

/// Move the items `moving` (each its id and its folder's id) into the folder `dest`: by
/// `MoveItem`, a batch at a time; those the server won't move into another mailbox, one at a
/// time by a checked copy ([`move_across`]). One already gone is passed over.
pub(super) fn move_items(c: &Client, moving: &[(String, String)], dest: &str) -> Result<()> {
    for chunk in moving.chunks(BATCH) {
        let wanted: Vec<String> = chunk.iter().map(|(id, _)| id.clone()).collect();
        let doc = c.call(&format!(
            "<m:MoveItem><m:ToFolderId>{}</m:ToFolderId><m:ItemIds>{}</m:ItemIds></m:MoveItem>",
            folder_ref(Some(dest)),
            item_ids(&wanted)
        ))?;
        let answers = messages(&doc);
        let mut across: Vec<&(String, String)> = Vec::new();
        if answers.len() == chunk.len() {
            for (item, m) in chunk.iter().zip(&answers) {
                if crosses(m) {
                    across.push(item);
                } else if !gone(m) {
                    check_message(m)?;
                }
            }
        } else if answers.iter().any(|m| crosses(m)) {
            // Which ones it refused can't be told: each asked alone (one moved already is gone).
            for item in chunk {
                let m = c.call(&format!(
                    "<m:MoveItem><m:ToFolderId>{}</m:ToFolderId><m:ItemIds>{}</m:ItemIds></m:MoveItem>",
                    folder_ref(Some(dest)),
                    item_ids(std::slice::from_ref(&item.0))
                ))?;
                match messages(&m).first() {
                    Some(m) if crosses(m) => across.push(item),
                    Some(m) if !gone(m) => check_message(m)?,
                    _ => {}
                }
            }
        } else {
            for m in answers.iter().filter(|m| !gone(m)) {
                check_message(m)?;
            }
        }
        for (id, from) in across {
            move_across(c, id, from, dest)?;
        }
    }
    Ok(())
}

/// What a message's copy in another mailbox needs from it: its source, whether it was read,
/// when it was received and its Message-ID (both as the server writes them, within their
/// limits), each when the server gives it; and what's kept beside its source that is safe to
/// give the other mailbox ([`kept_marks`]): its categories, and its marks as properties (each
/// its `ExtendedFieldURI` and value).
#[derive(Debug)]
pub struct CopySource {
    pub raw: Vec<u8>,
    pub read: bool,
    pub draft: bool,
    pub received: Option<String>,
    pub message_id: Option<String>,
    pub categories: Vec<String>,
    pub marks: Vec<(String, String)>,
}

/// The most categories a copy is given.
const CATEGORIES_MAX: usize = 100;
/// The longest category name, and follow-up text (its request, its title), a copy is given.
const MARK_CHARS: usize = 255;

/// The mailbox a folder of another mailbox opened here is in (`None`: the account's own, or
/// not known), for its requests to be anchored there.
fn mailbox_of(c: &Client, folder: &str) -> Option<String> {
    c.shared_roles.borrow().get(folder).map(|(address, _)| address.clone())
}

/// `f` anchored to `mailbox` when it's another's.
fn at<T>(c: &Client, mailbox: Option<&str>, f: impl FnOnce() -> Result<T>) -> Result<T> {
    match mailbox {
        Some(m) => c.anchored_to(m, f),
        None => f(),
    }
}

/// One message (`id`, in the folder `from`) moved into `dest`, in another mailbox, by a checked
/// copy: read, filed there, found and checked there, and only then removed here. Once a copy may
/// have been filed, a failure is said as final ([`NetError::Refused`]): the change isn't tried
/// again, which would file another.
fn move_across(c: &Client, id: &str, from: &str, dest: &str) -> Result<()> {
    let here = copy_across(c, id, from, dest)?;
    // The copy is there, as it should be: only now does the original go, as Delete puts it in
    // its mailbox's Deleted Items (another's too: the server puts it in that mailbox's own).
    match at(c, here.as_deref(), || {
        c.call_all_present(&format!(
            "<m:DeleteItem DeleteType=\"MoveToDeletedItems\" {WHATEVER_IS_THERE}><m:ItemIds>{}</m:ItemIds></m:DeleteItem>",
            item_ids(&[id.to_string()])
        ))
    }) {
        Ok(_) => Ok(()),
        Err(e) => Err(NetError::Refused(format!(
            "the message was copied into the other mailbox, but the original couldn't be removed, so it's in both: {}",
            plain(&e)
        ))),
    }
}

/// One message (`id`, in the folder `from`) copied into `dest`, in another mailbox: read, filed
/// there, found and checked there. The mailbox it is in (`None`: the account's own). A failure
/// once a copy may have been filed is final ([`NetError::Refused`]).
pub(super) fn copy_across(c: &Client, id: &str, from: &str, dest: &str) -> Result<Option<String>> {
    let (here, there) = (mailbox_of(c, from), mailbox_of(c, dest));
    let original = at(c, here.as_deref(), || read_original(c, id)).map_err(|e| {
        e.reworded(|why| format!("the message couldn't be read to be copied into the other mailbox, so it stays where it was: {why}"))
    })?;
    // What the folder has already of that message (a copy filed before): the new one is told
    // apart from those when the server's answer is lost.
    let before = match &original.message_id {
        Some(mid) => at(c, there.as_deref(), || copies_in(c, dest, mid))?,
        None => Vec::new(),
    };
    let made = at(c, there.as_deref(), || file_copy(c, &original, dest))
        .map_err(|e| e.reworded(|why| format!("no copy of the message could be filed in the other mailbox, so it stays where it was: {why}")))?;
    if let Err(e) = at(c, there.as_deref(), || checked_copy(c, &original, dest, made.as_ref(), &before)) {
        return Err(NetError::Refused(format!("{}, so the message stays where it was", plain(&e))));
    }
    Ok(here)
}

/// The messages of the folder `dest` (wherever its mailbox) with the Message-ID `mid`, as
/// written.
pub(super) fn like(c: &Client, dest: &str, mid: &str) -> Result<Vec<String>> {
    let there = mailbox_of(c, dest);
    Ok(at(c, there.as_deref(), || copies_in(c, dest, mid))?.into_iter().map(|(id, _)| id).collect())
}

/// The messages of `folder` (wherever its mailbox) with the Message-ID `mid` (no angle brackets: Exchange keeps
/// them, and it's looked for with and without), with what tells them apart.
pub(in crate::exchange::ews) fn alike(c: &Client, folder: &str, mid: &str) -> Result<Vec<Found>> {
    let there = mailbox_of(c, folder);
    for want in [format!("<{mid}>"), mid.to_string()] {
        let m = at(c, there.as_deref(), || {
            c.call_one(&format!(
                "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
                 <t:FieldURI FieldURI=\"item:Subject\"/><t:FieldURI FieldURI=\"item:DateTimeReceived\"/><t:FieldURI FieldURI=\"item:Size\"/>\
                 <t:FieldURI FieldURI=\"item:DateTimeSent\"/></t:AdditionalProperties></m:ItemShape>\
                 <m:IndexedPageItemView MaxEntriesReturned=\"{COPIES_LOOKED_AT}\" Offset=\"0\" BasePoint=\"Beginning\"/>\
                 <m:Restriction><t:IsEqualTo><t:FieldURI FieldURI=\"message:InternetMessageId\"/>\
                 <t:FieldURIOrConstant><t:Constant Value=\"{}\"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction>\
                 <m:ParentFolderIds><t:FolderId Id=\"{}\"/></m:ParentFolderIds></m:FindItem>",
                esc(&want),
                esc(folder)
            ))
        })?;
        let time = |it: &El, field: &str| it.text_of(field).and_then(jmap::utc_date).unwrap_or(0);
        let found: Vec<Found> = m
            .find("Items")
            .map(|i| i.kids.as_slice())
            .unwrap_or_default()
            .iter()
            .take(COPIES_LOOKED_AT)
            .filter_map(|it| {
                Some(Found {
                    id: it.child("ItemId").and_then(|i| i.attr("Id")).filter(|i| !i.is_empty())?.to_string(),
                    received: time(it, "DateTimeReceived"),
                    sent: time(it, "DateTimeSent"),
                    size: it.text_of("Size").and_then(|s| s.trim().parse().ok()).unwrap_or(0),
                    subject: Some(it.text_of("Subject").unwrap_or_default().to_string()),
                })
            })
            .collect();
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

/// The flag of a message brought from another account, as Outlook writes it ([MS-OXOFLAG]
/// 3.1.4.1.3): its days (each in its two properties), its title and its reminder. The reminder in
/// the user's `own` mailbox only: it would ring for another's owner.
fn follow_up_props(marks: &TransferMarks, own: bool) -> Vec<(String, String)> {
    let complete = marks.complete();
    if !marks.flagged && !complete {
        return Vec::new();
    }
    let f = &marks.follow_up;
    let time = quatrelle_jmap::utc_date_string;
    let mut props = vec![(FLAG_STATUS.to_string(), if marks.flagged { "2" } else { "1" }.to_string())];
    if !marks.flagged && marks.completed > 0 {
        props.push((COMPLETE_TIME.to_string(), time(marks.completed)));
    }
    for (day, task, common) in [(f.start, task_start(), common_start()), (f.due, task_due(), common_end())] {
        if day > 0 {
            props.push((task, time(day)));
            props.push((common, time(crate::system_zone().to_utc(day))));
        }
    }
    if !f.title.trim().is_empty() && f.title.chars().count() <= MARK_CHARS && !f.title.chars().any(char::is_control) {
        props.push((todo_title(), f.title.clone()));
    }
    if own && marks.flagged && f.reminder > 0 {
        props.push((reminder_set(), "true".to_string()));
        props.push((reminder_time(), time(f.reminder)));
        props.push((reminder_signal(), time(f.reminder)));
    }
    props
}

/// A message brought from another account, filed in the folder `dest` (wherever its mailbox) with
/// its marks: its id, or `None` when the answer was lost.
pub(super) fn file_brought(c: &Client, dest: &str, raw: &[u8], marks: &TransferMarks) -> Result<Option<String>> {
    let there = mailbox_of(c, dest);
    let mut props = follow_up_props(marks, there.is_none());
    // The last thing done with it: one of the two, as Exchange keeps it.
    if marks.answered || marks.forwarded {
        let (verb, icon) = crate::ews::replied_verb(marks.forwarded, false);
        props.push((LAST_VERB.to_string(), verb.to_string()));
        props.push((ICON_INDEX.to_string(), icon.to_string()));
    }
    let named = |n: &&String| !n.trim().is_empty() && n.chars().count() <= MARK_CHARS && !n.chars().any(char::is_control);
    let source = CopySource {
        raw: raw.to_vec(),
        read: marks.seen,
        draft: marks.draft,
        received: marks.received.filter(|t| *t > 0).map(quatrelle_jmap::utc_date_string),
        message_id: None,
        categories: marks.categories.iter().map(|(_, n)| n).filter(named).take(CATEGORIES_MAX).cloned().collect(),
        marks: props,
    };
    Ok(at(c, there.as_deref(), || file_copy(c, &source, dest))?.filter(|id| !id.is_empty()))
}

/// Whether the message `id` is in the folder `dest`, found by its Message-ID (as written) when it
/// has one. One the server didn't keep read, or unread, as asked is marked so again.
pub(super) fn is_there(c: &Client, dest: &str, id: &str, mid: Option<&str>, read: bool) -> Result<bool> {
    let there = mailbox_of(c, dest);
    at(c, there.as_deref(), || {
        let is = match mid {
            Some(mid) => copies_in(c, dest, mid)?.into_iter().find(|(i, _)| i == id).map(|(_, read)| read),
            None => Some(read_state(c, id)?),
        };
        let Some(is) = is else { return Ok(false) };
        match set_read(c, id, is, read) {
            Err(e) if e.is_fatal() || e.is_refused_sign_in() => Err(e),
            Err(e) => {
                log::info!("ews: a message brought from another account isn't marked read or unread as it was: {}", masked(&plain(&e)));
                Ok(true)
            }
            Ok(()) => Ok(true),
        }
    })
}

/// The source of the message `id`, in the folder `dest`.
pub(super) fn source_there(c: &Client, dest: &str, id: &str) -> Result<Vec<u8>> {
    let there = mailbox_of(c, dest);
    at(c, there.as_deref(), || c.download(id))
}

/// An error's words alone (its kind aside).
fn plain(e: &NetError) -> String {
    match e {
        NetError::No(s) | NetError::Later(s) | NetError::Protocol(s) | NetError::Gone(s) | NetError::Refused(s) => s.clone(),
        other => other.to_string(),
    }
}

/// An error said again in other words.
trait Reworded {
    /// For later when it was for later, else a refusal: its words made by `f` from the old ones.
    /// The connection lost or the sign-in refused stay as they are: nothing was filed, and the
    /// change waits for the server (or the password) rather than being said refused.
    fn reworded(self, f: impl FnOnce(String) -> String) -> NetError;
}

impl Reworded for NetError {
    fn reworded(self, f: impl FnOnce(String) -> String) -> NetError {
        match self {
            e if e.is_fatal() || e.is_refused_sign_in() => e,
            NetError::Later(s) => NetError::Later(f(s)),
            other => {
                let words = plain(&other);
                NetError::No(f(words))
            }
        }
    }
}

/// Whether a date as the server writes it can go back to it as it is (`2026-10-19T09:00:00Z`).
fn plain_time(t: &str) -> bool {
    !t.is_empty() && t.len() <= 40 && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | ':' | 'T' | 'Z' | '.' | '+'))
}

/// The message `id` read: its source and what its copy keeps of it.
fn read_original(c: &Client, id: &str) -> Result<CopySource> {
    let marks: String = [FLAG_STATUS, COMPLETE_TIME, LAST_VERB, LAST_VERB_TIME, ICON_INDEX]
        .map(str::to_string)
        .into_iter()
        .chain([task_start(), task_due(), common_start(), common_end(), flag_request(), todo_title()])
        .collect();
    let m = c.call_one(&format!(
        "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:IncludeMimeContent>true</t:IncludeMimeContent>\
         <t:AdditionalProperties><t:FieldURI FieldURI=\"message:IsRead\"/><t:FieldURI FieldURI=\"item:DateTimeReceived\"/>\
         <t:FieldURI FieldURI=\"message:InternetMessageId\"/><t:FieldURI FieldURI=\"item:Categories\"/>{marks}</t:AdditionalProperties></m:ItemShape>\
         <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
        esc(id)
    ))?;
    copy_source_read(&m)
}

/// What a message keeps beside its source that its copy in another mailbox is given, as far as
/// it's safe to: its categories (by name, as Outlook copies them); its follow-up flag, flagged or
/// complete, with when it was completed, its dates, its request and its title; and whether it was
/// replied to or forwarded, when and its icon. Each value only as Exchange writes it (a time as
/// a time, a flag, a verb or an icon among those it has, a text within its limit): the copy's
/// filing must never fail for one. Never its reminder, which would ring for the other
/// mailbox's owner.
fn kept_marks(it: &El) -> (Vec<String>, Vec<(String, String)>) {
    let plain_text = |t: &str| !t.trim().is_empty() && t.chars().count() <= MARK_CHARS && !t.chars().any(char::is_control);
    let categories: Vec<String> = it
        .child("Categories")
        .map(|c| c.children("String").map(|s| s.text.trim()).filter(|s| plain_text(s)).take(CATEGORIES_MAX).map(str::to_string).collect())
        .unwrap_or_default();
    let mut marks: Vec<(String, String)> = Vec::new();
    let status = extended(it, "0x1090").filter(|s| matches!(s, 1 | 2));
    if let Some(status) = status {
        marks.push((FLAG_STATUS.to_string(), status.to_string()));
        if let Some(t) = extended_text(it, "0x1091").map(str::trim).filter(|t| status == 1 && plain_time(t)) {
            marks.push((COMPLETE_TIME.to_string(), t.to_string()));
        }
        for (set, id, uri) in [
            ("Task", PID_LID_TASK_START_DATE, task_start()),
            ("Task", PID_LID_TASK_DUE_DATE, task_due()),
            ("Common", PID_LID_COMMON_START, common_start()),
            ("Common", PID_LID_COMMON_END, common_end()),
        ] {
            if let Some(t) = extended_lid(it, set, id).map(str::trim).filter(|t| plain_time(t)) {
                marks.push((uri, t.to_string()));
            }
        }
        for (id, uri) in [(PID_LID_FLAG_REQUEST, flag_request()), (PID_LID_TO_DO_TITLE, todo_title())] {
            if let Some(t) = extended_lid(it, "Common", id).map(str::trim).filter(|t| plain_text(t)) {
                marks.push((uri, t.to_string()));
            }
        }
    }
    if let Some(verb) = extended(it, "0x1081").filter(|v| matches!(*v, VERB_REPLY | VERB_REPLY_ALL | VERB_FORWARD)) {
        marks.push((LAST_VERB.to_string(), verb.to_string()));
        if let Some(t) = extended_text(it, "0x1082").map(str::trim).filter(|t| plain_time(t)) {
            marks.push((LAST_VERB_TIME.to_string(), t.to_string()));
        }
        if let Some(icon) = extended(it, "0x1080").filter(|i| matches!(i, 0x105 | 0x106)) {
            marks.push((ICON_INDEX.to_string(), icon.to_string()));
        }
    }
    (categories, marks)
}

/// Whether a Message-ID can be looked for exactly as the server writes it, its brackets included:
/// [`plain_message_id`] reads what's inside them, blanks trimmed, so it doesn't see a line break
/// left there.
fn kept_whole(mid: &str) -> bool {
    plain_message_id(mid).is_some() && mid.len() <= 998 && !mid.chars().any(char::is_control)
}

/// A `GetItem` answer's message (its response message, `m`) read to be copied: its source,
/// read state, date of arrival and Message-ID. Without a source or a read state, an error.
pub fn copy_source_read(m: &El) -> Result<CopySource> {
    let it = m.find("Items").and_then(|i| i.kids.first()).ok_or_else(|| NetError::Protocol("the server didn't give the message".into()))?;
    let mime = it.child("MimeContent").ok_or_else(|| NetError::Protocol("the message has no source".into()))?;
    let raw = unb64(&mime.text).filter(|r| !r.is_empty()).ok_or_else(|| NetError::Protocol("a damaged message source".into()))?;
    let read = match it.text_of("IsRead").map(str::trim) {
        Some("true") => true,
        Some("false") => false,
        _ => return Err(NetError::Protocol("the server didn't say whether the message was read".into())),
    };
    let received = it.text_of("DateTimeReceived").map(str::trim).filter(|t| plain_time(t)).map(str::to_string);
    let message_id = it.text_of("InternetMessageId").map(str::trim).filter(|m| kept_whole(m)).map(str::to_string);
    let (categories, marks) = kept_marks(it);
    Ok(CopySource { raw, read, draft: false, received, message_id, categories, marks })
}

/// The messages of the folder `dest` with the Message-ID `mid`: each its id and whether it's read.
fn copies_in(c: &Client, dest: &str, mid: &str) -> Result<Vec<(String, bool)>> {
    let m = c.call_one(&format!(
        "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
         <t:FieldURI FieldURI=\"message:IsRead\"/></t:AdditionalProperties></m:ItemShape>\
         <m:IndexedPageItemView MaxEntriesReturned=\"{COPIES_LOOKED_AT}\" Offset=\"0\" BasePoint=\"Beginning\"/>\
         <m:Restriction><t:IsEqualTo><t:FieldURI FieldURI=\"message:InternetMessageId\"/>\
         <t:FieldURIOrConstant><t:Constant Value=\"{}\"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction>\
         <m:ParentFolderIds><t:FolderId Id=\"{}\"/></m:ParentFolderIds></m:FindItem>",
        esc(mid),
        esc(dest)
    ))?;
    Ok(copies_listed(&m))
}

/// The messages a `FindItem` answer's response message (`m`) lists: each its id and whether
/// it's read, [`COPIES_LOOKED_AT`] at most.
pub fn copies_listed(m: &El) -> Vec<(String, bool)> {
    let items = m.find("Items").map(|i| i.kids.as_slice()).unwrap_or_default();
    items
        .iter()
        .take(COPIES_LOOKED_AT)
        .filter_map(|it| {
            let id = it.child("ItemId").and_then(|i| i.attr("Id")).filter(|i| !i.is_empty())?;
            Some((id.to_string(), it.text_of("IsRead").map(str::trim) == Some("true")))
        })
        .collect()
}

/// What filing a copy gave: its id, when the server's answer said it; `None` when the answer
/// was lost on the way (it may have been filed).
type Made = Option<String>;

/// The copy filed in `dest` as mail received (never a draft), read or not as the original and
/// with its date of arrival, its categories and marks: on a connection of its own, and never
/// asked again once it went out whole (with no answer, it may have been filed).
fn file_copy(c: &Client, original: &CopySource, dest: &str) -> Result<Made> {
    // `MSGFLAG_READ`, and `MSGFLAG_UNSENT` for a draft.
    let flags = i32::from(original.read) + if original.draft { 8 } else { 0 };
    let mut received = original
        .received
        .as_deref()
        .map(|t| {
            format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x0E06\" PropertyType=\"SystemTime\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                esc(t)
            )
        })
        .unwrap_or_default();
    for (uri, value) in &original.marks {
        received.push_str(&format!("<t:ExtendedProperty>{uri}<t:Value>{}</t:Value></t:ExtendedProperty>", esc(value)));
    }
    // After its source, before its properties, as the schema orders them.
    let categories = if original.categories.is_empty() {
        String::new()
    } else {
        format!("<t:Categories>{}</t:Categories>", original.categories.iter().map(|n| format!("<t:String>{}</t:String>", esc(n))).collect::<String>())
    };
    *c.conn.borrow_mut() = None;
    c.once.set(true);
    let answer = c.call_one(&format!(
        "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:FolderId Id=\"{}\"/></m:SavedItemFolderId>\
         <m:Items><t:Message><t:MimeContent CharacterSet=\"UTF-8\">{}</t:MimeContent>{categories}\
         <t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x0E07\" PropertyType=\"Integer\"/><t:Value>{flags}</t:Value></t:ExtendedProperty>\
         {received}</t:Message></m:Items></m:CreateItem>",
        esc(dest),
        b64(&original.raw)
    ));
    c.once.set(false);
    let lost = c.lost.get();
    match answer {
        Ok(m) => Ok(Some(m.find("ItemId").and_then(|i| i.attr("Id")).filter(|i| !i.is_empty()).map(str::to_string).unwrap_or_default())),
        Err(e) if lost => {
            log::info!("ews: a copy filed in another mailbox had its answer lost ({}); looked for there", plain(&e));
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The copy found in `dest` (by the id its filing gave, else as the one message with the
/// original's Message-ID that wasn't there `before`) and given the original's read state. Not
/// found, or its state not taken, it's taken away again (into the Recoverable Items of the
/// mailbox, out of sight); an error says what.
fn checked_copy(c: &Client, original: &CopySource, dest: &str, made: Option<&String>, before: &[(String, bool)]) -> Result<()> {
    let given = made.filter(|m| !m.is_empty());
    let Some(mid) = original.message_id.as_deref() else {
        // Without a Message-ID, only the id its filing gave finds it.
        let Some(copy) = given else {
            return Err(NetError::No("the other mailbox's answer was lost, and its copy can't be told apart (a copy may be there too)".into()));
        };
        return match read_state(c, copy).and_then(|read| set_read(c, copy, read, original.read)) {
            Ok(()) => Ok(()),
            Err(e) => Err(retired(c, copy, &format!("the message's copy in the other mailbox couldn't be checked ({})", plain(&e)))),
        };
    };
    let found = match copies_in(c, dest, mid) {
        Ok(found) => found,
        Err(e) => {
            let why = format!("the message's copy in the other mailbox couldn't be looked for ({})", plain(&e));
            return Err(match given {
                Some(copy) => retired(c, copy, &why),
                None => NetError::No(format!("{why} (a copy may be there too)")),
            });
        }
    };
    let new: Vec<&(String, bool)> = found.iter().filter(|(id, _)| !before.iter().any(|(b, _)| b == id)).collect();
    let copy = match given.and_then(|g| found.iter().find(|(id, _)| id == g)) {
        Some(copy) => copy,
        None => match new.as_slice() {
            [one] => *one,
            [] => {
                let why = "the message's copy wasn't found in the other mailbox";
                return Err(match given {
                    Some(copy) => retired(c, copy, why),
                    None => NetError::No(why.into()),
                });
            }
            _ => {
                return Err(NetError::No(
                    "the message's copy in the other mailbox can't be told apart from others there (a copy may be there too)".into(),
                ));
            }
        },
    };
    if let Err(e) = set_read(c, &copy.0, copy.1, original.read) {
        return Err(retired(c, &copy.0, &format!("the message's copy in the other mailbox couldn't be given its read state ({})", plain(&e))));
    }
    Ok(())
}

/// Whether the message `id` is read, as the server says.
fn read_state(c: &Client, id: &str) -> Result<bool> {
    let m = c.call_one(&format!(
        "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"message:IsRead\"/>\
         </t:AdditionalProperties></m:ItemShape><m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
        esc(id)
    ))?;
    match m.find("IsRead").map(|r| r.text.trim()) {
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        _ => Err(NetError::Protocol("the server didn't say whether the copy was read".into())),
    }
}

/// The copy `id`, read or not as `is`, made read or not as `wanted`, and seen so.
fn set_read(c: &Client, id: &str, is: bool, wanted: bool) -> Result<()> {
    if is == wanted {
        return Ok(());
    }
    c.call_all(&format!(
        "<m:UpdateItem MessageDisposition=\"SaveOnly\" ConflictResolution=\"AlwaysOverwrite\"><m:ItemChanges><t:ItemChange>\
         <t:ItemId Id=\"{}\"/><t:Updates><t:SetItemField><t:FieldURI FieldURI=\"message:IsRead\"/><t:Message><t:IsRead>{wanted}</t:IsRead>\
         </t:Message></t:SetItemField></t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>",
        esc(id)
    ))?;
    if read_state(c, id)? != wanted {
        return Err(NetError::No("the server didn't keep it".into()));
    }
    Ok(())
}

/// The copy `id` taken away again (`why` it is), into its mailbox's Recoverable Items: the
/// error to give, which says when it couldn't be.
fn retired(c: &Client, id: &str, why: &str) -> NetError {
    match c.call_all_present(&format!(
        "<m:DeleteItem DeleteType=\"SoftDelete\" {WHATEVER_IS_THERE}><m:ItemIds>{}</m:ItemIds></m:DeleteItem>",
        item_ids(&[id.to_string()])
    )) {
        Ok(_) => NetError::No(why.to_string()),
        Err(e) => {
            log::warn!("ews: a copy filed in another mailbox couldn't be taken away again: {}", quatrelle_model::job::refusal_for_log(&plain(&e)));
            NetError::No(format!("{why}, and that copy couldn't be taken away again ({})", plain(&e)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another person's mailbox gets the days and the title, never the reminder: it would ring
    /// for them.
    #[test]
    fn a_reminder_never_goes_to_another_persons_mailbox() {
        let follow_up = quatrelle_model::FollowUp { start: 86_400, due: 172_800, reminder: 90_000, title: "Call Zoe back".into() };
        let marks = TransferMarks { flagged: true, follow_up, ..Default::default() };
        let written = |own: bool| follow_up_props(&marks, own).into_iter().map(|(uri, _)| uri).collect::<Vec<_>>();
        assert!([reminder_set(), reminder_time(), reminder_signal()].iter().all(|r| written(true).contains(r) && !written(false).contains(r)));
        assert!(written(false).contains(&task_due()) && written(false).contains(&todo_title()));
        assert!(follow_up_props(&TransferMarks { flagged: false, ..marks.clone() }, true).is_empty(), "no flag, nothing of it");
    }

    /// The Message-ID a `GetItem` answer gives, as [`copy_source_read`] keeps it.
    fn kept(mid: &str) -> Option<String> {
        let xml = format!(
            "<m:GetItemResponseMessage><m:Items><t:Message><t:MimeContent>RnJvbTogYQ0KDQpi</t:MimeContent>\
             <t:InternetMessageId>{}</t:InternetMessageId><t:IsRead>true</t:IsRead></t:Message></m:Items></m:GetItemResponseMessage>",
            esc(mid)
        );
        let root = crate::ews::parse(&xml);
        copy_source_read(root.find("GetItemResponseMessage").unwrap()).unwrap().message_id
    }

    /// Kept as the server writes it only when it can be looked for as it is: a line break just
    /// inside its brackets was let through (found by fuzzing), and the copy was then looked for
    /// under an id it doesn't have.
    #[test]
    fn a_message_id_is_kept_only_when_it_can_be_looked_for_as_it_is() {
        assert_eq!(kept("<a@example.org>").as_deref(), Some("<a@example.org>"));
        assert_eq!(kept(" <a@example.org>\r\n").as_deref(), Some("<a@example.org>"), "blanks around it aren't its own");
        for bad in ["<\na@example.org>", "<a@example.org\t>", "<a\n@example.org>", "<>", "< >"] {
            assert_eq!(kept(bad), None, "{bad:?}");
        }
        let longest = format!("<{}>", "a".repeat(996));
        assert_eq!(kept(&longest).as_deref(), Some(longest.as_str()));
        assert_eq!(kept(&format!("<{}>", "a".repeat(997))), None, "a header line's limit, its brackets counted");
    }
}
