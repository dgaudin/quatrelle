// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: changes made here applied on the server (flags, moves, deletions, folders), drafts stored and mail sent.

use quatrelle_model::job::transfer::TransferMarks;

use super::*;

pub(super) mod between;
mod copy;
mod delayed;

pub use between::{COPIES_LOOKED_AT, CopySource, copies_listed, copy_source_read};
pub use delayed::{HELD_LOOKED_AT, Held, found_on_server, held_listed, time_kept};
pub(crate) use delayed::{call_off, forget, looked_at, make_in_outbox, outbox_ids, recall, take_back, waits_there};

/// The longest subject Exchange keeps (issue #392).
const SUBJECT_MAX: usize = 255;

/// A subject as Exchange and Microsoft 365 are given it: one line ([`quatrelle_mime::clean_subject`]),
/// no longer than they keep, cut at a character.
pub(crate) fn exchange_subject(subject: &str) -> String {
    quatrelle_mime::clean_subject(subject).chars().take(SUBJECT_MAX).collect()
}

fn item_ids(ids: &[String]) -> String {
    ids.iter().map(|id| format!("<t:ItemId Id=\"{}\"/>", esc(id))).collect()
}

fn folder_ref(id: Option<&str>) -> String {
    match id {
        Some(id) => format!("<t:FolderId Id=\"{}\"/>", esc(id)),
        None => "<t:DistinguishedFolderId Id=\"msgfolderroot\"/>".into(),
    }
}

/// Put a category on messages or take it off, as Outlook does: Exchange keeps an item's
/// categories as a list of names, so each one's list is read and written back with the name in
/// it, or without.
fn set_category(c: &Client, ids: &[(String, String)], name: &str, on: bool) -> Result<()> {
    for chunk in ids.chunks(BATCH) {
        let wanted: Vec<String> = chunk.iter().map(|(id, _)| id.clone()).collect();
        let doc = c.call(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"item:Categories\"/>\
             </t:AdditionalProperties></m:ItemShape><m:ItemIds>{}</m:ItemIds></m:GetItem>",
            item_ids(&wanted)
        ))?;
        let mut changes = String::new();
        // One that's gone meanwhile is passed over.
        for it in messages(&doc).iter().filter(|m| m.attr("ResponseClass") != Some("Error")).filter_map(|m| m.find("Items")?.kids.first()) {
            let Some(id) = it.child("ItemId").and_then(|i| i.attr("Id")) else { continue };
            let mut names: Vec<String> =
                it.child("Categories").map(|l| l.children("String").map(|s| s.text.trim().to_string()).collect()).unwrap_or_default();
            if names.iter().any(|n| n.eq_ignore_ascii_case(name)) == on {
                continue;
            }
            if on {
                names.push(name.to_string());
            } else {
                names.retain(|n| !n.eq_ignore_ascii_case(name));
            }
            let update = if names.is_empty() {
                "<t:DeleteItemField><t:FieldURI FieldURI=\"item:Categories\"/></t:DeleteItemField>".to_string()
            } else {
                // The item as the server named its kind (a meeting request isn't a message).
                let list: String = names.iter().map(|n| format!("<t:String>{}</t:String>", esc(n))).collect();
                format!(
                    "<t:SetItemField><t:FieldURI FieldURI=\"item:Categories\"/><t:{kind}><t:Categories>{list}</t:Categories></t:{kind}></t:SetItemField>",
                    kind = it.name
                )
            };
            changes.push_str(&format!("<t:ItemChange><t:ItemId Id=\"{}\"/><t:Updates>{update}</t:Updates></t:ItemChange>", esc(id)));
        }
        // A mark: one gone between the reading and the writing counts as done too.
        if !changes.is_empty() {
            c.call_all_present(&format!(
                "<m:UpdateItem MessageDisposition=\"SaveOnly\" ConflictResolution=\"AlwaysOverwrite\"><m:ItemChanges>{changes}</m:ItemChanges></m:UpdateItem>"
            ))?;
        }
    }
    Ok(())
}

/// `PidTagFlagStatus`: 2 flagged, 1 its follow-up complete.
const FLAG_STATUS: &str = "<t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/>";
/// `PidTagFlagCompleteTime`: when the follow-up was marked complete.
const COMPLETE_TIME: &str = "<t:ExtendedFieldURI PropertyTag=\"0x1091\" PropertyType=\"SystemTime\"/>";
/// `PidTagFollowupIcon`: the colour of a flag Outlook set.
const FOLLOW_UP_ICON: &str = "<t:ExtendedFieldURI PropertyTag=\"0x1095\" PropertyType=\"Integer\"/>";

/// The follow-up dates, its reminder and its title, in the property sets Exchange keeps them
/// (MS-OXOFLAG 2.2.1, MS-OXPROPS 1.3.2): `PidLidTaskStartDate` and `PidLidTaskDueDate` in
/// PSETID_Task, `PidLidReminderSet`, `PidLidReminderTime`, `PidLidReminderSignalTime` and
/// `PidLidFlagRequest` in PSETID_Common.
fn task_start() -> String {
    lid_uri("Task", PID_LID_TASK_START_DATE, "SystemTime")
}
fn task_due() -> String {
    lid_uri("Task", PID_LID_TASK_DUE_DATE, "SystemTime")
}
/// `PidLidCommonStart`/`PidLidCommonEnd` (0x8516/0x8517 = 34070/34071, [MS-OXPROPS]): set with the
/// Task dates ([MS-OXOFLAG] 3.1.4.1.3 says they MUST be), the same midnight in the user's
/// local time zone.
fn common_start() -> String {
    lid_uri("Common", PID_LID_COMMON_START, "SystemTime")
}
fn common_end() -> String {
    lid_uri("Common", PID_LID_COMMON_END, "SystemTime")
}
fn reminder_set() -> String {
    lid_uri("Common", PID_LID_REMINDER_SET, "Boolean")
}
fn reminder_time() -> String {
    lid_uri("Common", PID_LID_REMINDER_TIME, "SystemTime")
}
fn reminder_signal() -> String {
    lid_uri("Common", PID_LID_REMINDER_SIGNAL_TIME, "SystemTime")
}
fn flag_request() -> String {
    lid_uri("Common", PID_LID_FLAG_REQUEST, "String")
}
/// `PidLidToDoTitle` (0x85A4 = 34212): the task's title, the flag's own property
/// ([MS-OXOFLAG] 3.1.4.1.3), so Clear Flag takes it off too.
fn todo_title() -> String {
    lid_uri("Common", PID_LID_TO_DO_TITLE, "String")
}

/// `PidTagLastVerbExecuted`: the last thing done with a message (replied, forwarded).
const LAST_VERB: &str = "<t:ExtendedFieldURI PropertyTag=\"0x1081\" PropertyType=\"Integer\"/>";
/// `PidTagLastVerbExecutionTime`: when.
const LAST_VERB_TIME: &str = "<t:ExtendedFieldURI PropertyTag=\"0x1082\" PropertyType=\"SystemTime\"/>";
/// `PidTagIconIndex`: the icon Outlook's list draws for it.
const ICON_INDEX: &str = "<t:ExtendedFieldURI PropertyTag=\"0x1080\" PropertyType=\"Integer\"/>";

/// An update setting a property to a value.
fn set(field: &str, value: &str) -> String {
    format!(
        "<t:SetItemField>{field}<t:Message><t:ExtendedProperty>{field}<t:Value>{value}</t:Value></t:ExtendedProperty></t:Message></t:SetItemField>"
    )
}

/// Replied to (to all, or not) or forwarded, as Outlook marks the original when it sends its reply
/// or forward ([MS-OXOMSG]: `PidTagLastVerbExecuted` the verb, `PidTagLastVerbExecutionTime` now,
/// `PidTagIconIndex` the icon, [`super::replied_verb`]): Quatrelle sends its own message
/// (`CreateItem` with its source), so Exchange marks nothing by itself.
fn replied(forward: bool, all: bool) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let (verb, icon) = super::replied_verb(forward, all);
    format!(
        "{}{}{}",
        set(LAST_VERB, &verb.to_string()),
        set(LAST_VERB_TIME, &quatrelle_jmap::utc_date_string(now)),
        set(ICON_INDEX, &icon.to_string())
    )
}

/// An update setting the flag status.
fn flag_status(v: u8) -> String {
    format!(
        "<t:SetItemField>{FLAG_STATUS}<t:Message><t:ExtendedProperty>{FLAG_STATUS}<t:Value>{v}</t:Value></t:ExtendedProperty></t:Message></t:SetItemField>"
    )
}

/// An update setting a property of a message to `value` (already escaped).
fn set_value(field: &str, value: &str) -> String {
    format!(
        "<t:SetItemField>{field}<t:Message><t:ExtendedProperty>{field}<t:Value>{value}</t:Value></t:ExtendedProperty></t:Message></t:SetItemField>"
    )
}

/// An update setting a `SystemTime` property to `at` (Unix seconds).
fn set_time(field: &str, at: i64) -> String {
    set_value(field, &quatrelle_jmap::utc_date_string(at))
}

/// An update deleting a property.
fn delete(field: &str) -> String {
    format!("<t:DeleteItemField>{field}</t:DeleteItemField>")
}

/// The updates for one follow-up date (`at`: the day's floating midnight, `day * 86_400`, as
/// `PidLidTask*Date` takes it, [MS-OXOTASK] 2.2.2.2.4): the Task property gets it as it is,
/// the Common one the same midnight in the local zone, both always set or both deleted
/// ([MS-OXOFLAG] 3.1.4.1.3).
fn date_updates(task: &str, common: &str, at: Option<i64>) -> String {
    match at {
        Some(at) => format!("{}{}", set_time(task, at), set_time(common, crate::system_zone().to_utc(at))),
        None => format!("{}{}", delete(task), delete(common)),
    }
}

/// The updates for the follow-up fields a change names: `Set` a value, `Clear` to take the
/// property off, unnamed (`None`) left as the server has it — a partial change doesn't erase
/// what this computer didn't know.
fn follow_up_updates(start: Option<FieldChange>, due: Option<FieldChange>, reminder: Option<FieldChange>, title: Option<Option<String>>) -> String {
    // Only the fields named are written: the engine applies the "a start goes with a due"
    // rule ([MS-OXOTASK]) itself, and only when the server has no due yet — a named start
    // never rewrites a due the server already has.
    let mut out = String::new();
    if let Some(c) = start {
        out.push_str(&date_updates(&task_start(), &common_start(), c.value()));
    }
    if let Some(c) = due {
        out.push_str(&date_updates(&task_due(), &common_end(), c.value()));
    }
    // A reminder's time of day and the moment it rings are the same moment here: Outlook keeps
    // the day it is due in `PidLidReminderTime` and the moment in `PidLidReminderSignalTime`
    // ([MS-OXOFLAG] 2.2.1), and Quatrelle has one time, which both take.
    if let Some(c) = reminder {
        match c.value() {
            Some(at) => {
                out.push_str(&format!("{}{}{}", set_value(&reminder_set(), "true"), set_time(&reminder_time(), at), set_time(&reminder_signal(), at)))
            }
            None => out.push_str(&format!("{}{}{}", delete(&reminder_set()), delete(&reminder_time()), delete(&reminder_signal()))),
        }
    }
    // The task's title, as Outlook sets it with the flag ([MS-OXOFLAG] 3.1.4.1.3).
    if let Some(c) = title {
        match c {
            Some(t) => out.push_str(&set_value(&todo_title(), &esc(&t))),
            None => out.push_str(&delete(&todo_title())),
        }
    }
    out
}

/// Vote on a message (see [`Client::vote`]).
pub fn vote(c: &Client, st: &State, key: &MessageKey, choice: &str, subject: &str) -> Result<()> {
    let id = st.id(key.uid).filter(|_| key.validity == VALIDITY).ok_or_else(|| NetError::No("the message is no longer on the server".into()))?;
    c.vote(&id, choice, subject)
}

/// Items (each its id and its folder's path) with their folders by the server's id.
fn in_folders(st: &State, items: Vec<(String, String)>) -> Vec<(String, String)> {
    items.into_iter().map(|(id, from)| (id, st.mailbox(&from).map(str::to_string).unwrap_or_default())).collect()
}

/// Copy the messages `keys` into the folder `to`: which were seen to (copied, or gone from the
/// server), and why the others weren't.
pub(crate) fn copy_messages(c: &Client, st: &State, keys: &[MessageKey], to: &str) -> (Vec<bool>, Result<()>) {
    let mut done = vec![false; keys.len()];
    let dest = match st.mailbox(to) {
        Ok(d) => d.to_string(),
        Err(e) => return (done, Err(e.into())),
    };
    let known = |k: &MessageKey| st.id(k.uid).filter(|_| k.validity == VALIDITY).map(|id| (id, k.folder.clone()));
    let Some(items) = keys.iter().map(known).collect::<Option<Vec<_>>>() else {
        return (done, Err(NetError::No("a message is no longer on the server".into())));
    };
    for (at, step) in in_folders(st, items).chunks(BATCH).enumerate() {
        let (made, r) = copy::copy_items(c, step, &dest);
        done.iter_mut().skip(at.saturating_mul(BATCH)).zip(made).for_each(|(d, m)| *d = m);
        if r.is_err() {
            return (done, r);
        }
    }
    (done, Ok(()))
}

/// The messages of the folder `path` with the Message-ID `mid` (no angle brackets).
pub(crate) fn like(c: &Client, st: &State, path: &str, mid: &str) -> Result<Vec<String>> {
    between::like(c, st.mailbox(path)?, &format!("<{mid}>"))
}

/// [`like`], with what tells them apart.
pub(crate) fn alike(c: &Client, st: &State, path: &str, mid: &str) -> Result<Vec<jmap::Found>> {
    between::alike(c, st.mailbox(path)?, mid)
}

/// A message brought from another account filed in the folder `path` with its marks, as received
/// when it was: its id, or `None` when the answer was lost.
pub(crate) fn file_transfer(c: &Client, st: &State, path: &str, raw: &[u8], marks: &TransferMarks) -> Result<Option<String>> {
    between::file_brought(c, st.mailbox(path)?, raw, marks)
}

/// Whether the folder `path` has the message `id`, and with this Message-ID when it has one.
pub(crate) fn filed_there(c: &Client, st: &State, path: &str, id: &str, mid: Option<&str>, read: bool) -> Result<bool> {
    between::is_there(c, st.mailbox(path)?, id, mid.map(|m| format!("<{m}>")).as_deref(), read)
}

/// The source of the message `id` of the folder `path`, as the server writes it.
pub(crate) fn source_there(c: &Client, st: &State, path: &str, id: &str) -> Result<Vec<u8>> {
    between::source_there(c, st.mailbox(path)?, id)
}

/// Apply one change on the server.
pub fn apply_remote(c: &Client, st: &State, op: &Op) -> Result<()> {
    let ids = |keys: &[MessageKey]| -> Vec<(String, String)> {
        let found: Vec<(String, String)> =
            keys.iter().filter(|k| k.validity == VALIDITY).filter_map(|k| Some((st.id(k.uid)?, k.folder.clone()))).collect();
        // Said, not passed over in silence: such a change is made here only, and the server's
        // state comes back over it at the next full read of the folder.
        if found.len() < keys.len() {
            let account = keys.first().map_or("", |k| k.account.as_str());
            log::warn!("{account}: {} of {} messages have no server id: the change is made here only", keys.len() - found.len(), keys.len());
        }
        found
    };
    // The same change on each message, a batch at a time. A mark (`mark`: read, a flag, its
    // follow-up, replied) on a message the server no longer has (`ErrorItemNotFound`, in that
    // message's own answer) counts as done, as in Outlook's Cached Exchange Mode: the server
    // wins, its next sync takes the message off the list, and the others in the batch keep
    // theirs. Any other change to it (its subject, a policy tag) is refused, and said.
    let changed = |keys: &[MessageKey], change: &str, mark: bool| -> Result<()> {
        for chunk in ids(keys).chunks(BATCH) {
            let changes: String = chunk
                .iter()
                .map(|(id, _)| format!("<t:ItemChange><t:ItemId Id=\"{}\"/><t:Updates>{change}</t:Updates></t:ItemChange>", esc(id)))
                .collect();
            let body = format!(
                "<m:UpdateItem MessageDisposition=\"SaveOnly\" ConflictResolution=\"AlwaysOverwrite\"><m:ItemChanges>{changes}</m:ItemChanges></m:UpdateItem>"
            );
            if mark {
                c.call_all_present(&body)?;
            } else {
                c.call_all(&body)?;
            }
        }
        Ok(())
    };
    let update = |keys: &[MessageKey], change: &str| changed(keys, change, false);
    let mark = |keys: &[MessageKey], change: &str| changed(keys, change, true);
    match op {
        Op::SetFlag { keys, flag: Flag::Seen, on, .. } => mark(
            keys,
            &format!("<t:SetItemField><t:FieldURI FieldURI=\"message:IsRead\"/><t:Message><t:IsRead>{on}</t:IsRead></t:Message></t:SetItemField>"),
        ),
        // Flagged, as Outlook flags: status 2, no time done (a follow-up completed and flagged
        // again). No flag colour (`PidTagFollowupIcon`): Outlook takes a coloured flag for one of
        // its colour categories and puts that category on the message. The flag's request (`PidLidFlagRequest`) is NOT
        // written: [MS-OXOFLAG] 3.1.4.1.3 sets it only when absent, and writing it would replace
        // an Outlook-given "Review" with "Follow up"; the task's title goes with the flag
        // through `SetFollowUp` instead.
        Op::SetFlag { keys, flag: Flag::Flagged, on: true, .. } => mark(keys, &format!("{}{}", flag_status(2), delete(COMPLETE_TIME))),
        // Cleared, or marked complete (the engine takes the flag off first): none of the
        // flag's own. Its dates and reminder stay — Mark Complete keeps the days it was due by,
        // as the list shows them struck through; taking them off is a SetFollowUp of its own
        // (Clear Flag sends one).
        Op::SetFlag { keys, flag: Flag::Flagged, on: false, .. } => mark(
            keys,
            &format!(
                "{}{}{}{}{}",
                delete(FLAG_STATUS),
                delete(COMPLETE_TIME),
                delete(FOLLOW_UP_ICON),
                delete(&flag_request()),
                delete(&todo_title())
            ),
        ),
        // Its dates and reminder, as Follow Up › Custom… set them (and Add Reminder…): only the
        // fields the change names, the others left as the server has them.
        Op::SetFollowUp { keys, start, due, reminder, title } => {
            let change = follow_up_updates(*start, *due, *reminder, title.clone());
            if change.is_empty() { Ok(()) } else { mark(keys, &change) }
        }
        // Outlook's Mark Complete: status 1 and the time it was done, the flag's icon gone
        // ([MS-OXOFLAG] 3.1.4.2); taken off (Undo, or flagged again): none of it.
        Op::SetKeyword { keys, keyword, on, .. } if keyword.eq_ignore_ascii_case(quatrelle_model::FOLLOW_UP_COMPLETE) => {
            if *on {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
                let time = format!(
                    "<t:SetItemField>{COMPLETE_TIME}<t:Message><t:ExtendedProperty>{COMPLETE_TIME}<t:Value>{}</t:Value></t:ExtendedProperty></t:Message></t:SetItemField>",
                    quatrelle_jmap::utc_date_string(now)
                );
                // Done: its reminder goes with the icon (Outlook's Mark Complete); the days it
                // was due stay, as the list shows them struck through.
                mark(
                    keys,
                    &format!(
                        "{}{time}{}{}{}{}",
                        flag_status(1),
                        delete(FOLLOW_UP_ICON),
                        delete(&reminder_set()),
                        delete(&reminder_time()),
                        delete(&reminder_signal())
                    ),
                )
            } else {
                mark(keys, &format!("{}{}", delete(FLAG_STATUS), delete(COMPLETE_TIME)))
            }
        }
        Op::SetKeyword { keys, on, name: Some(name), .. } => set_category(c, &ids(keys), name, *on),
        // Replied to or forwarded here: the original marked as Outlook marks it.
        Op::SetFlag { keys, flag: flag @ (Flag::Answered | Flag::Forwarded), on: true, all } => mark(keys, &replied(*flag == Flag::Forwarded, *all)),
        // Exchange keeps the last thing done, which the next one replaces (the engine takes one
        // arrow off before it puts the other on); other keywords (`$Pinned`) are this computer's.
        Op::SetFlag { .. } | Op::SetKeyword { .. } => Ok(()),
        // Moved by the server; into another mailbox, where it won't move them, by a checked
        // copy ([`between::move_items`]).
        Op::Move { keys, to } => {
            let dest = st.mailbox(to)?.to_string();
            let moving = in_folders(st, ids(keys).into_iter().filter(|(_, from)| from != to).collect());
            between::move_items(c, &moving, &dest)
        }
        // The worker's go by `copy_mail`, which finds a lost answer's copies.
        Op::Copy { keys, to, .. } => {
            let dest = st.mailbox(to)?.to_string();
            for step in in_folders(st, ids(keys)).chunks(BATCH) {
                copy::copy_items(c, step, &dest).1?;
            }
            Ok(())
        }
        // Deleted for good as Outlook in Cached Exchange Mode deletes (Shift+Delete, Delete in
        // Deleted Items, emptying a folder): into Recoverable Items, where Recover Deleted Items
        // brings it back while the mailbox keeps deleted items; `HardDelete` left nothing to recover.
        // Quatrelle's own tidying (a draft's earlier copies, a sent draft's copy) is purged:
        // Outlook saves a draft in place and leaves no old versions to recover. One the server no
        // longer has (`ErrorItemNotFound`, in its own answer) counts as deleted, as in Outlook,
        // and the others in the batch go.
        Op::Expunge { keys, tidy } => {
            let gone: Vec<String> = ids(keys).into_iter().map(|(id, _)| id).collect();
            let how = if *tidy { "HardDelete" } else { "SoftDelete" };
            for chunk in gone.chunks(BATCH) {
                c.call_all_present(&format!(
                    "<m:DeleteItem DeleteType=\"{how}\" {WHATEVER_IS_THERE}><m:ItemIds>{}</m:ItemIds></m:DeleteItem>",
                    item_ids(chunk)
                ))?;
            }
            Ok(())
        }
        // Delete in another mailbox opened here whose Deleted Items isn't listed: the server puts
        // it in that mailbox's own (Exchange and grommunio both do, without the account having any
        // right there), as Outlook deletes there. Refused, nothing goes; the engine asks before
        // deleting it for good. One already moved by someone else (a shared mailbox's colleague)
        // is skipped, the rest going on: that isn't the refusal.
        Op::MoveToDeletedItems { keys } => {
            let gone: Vec<String> = ids(keys).into_iter().map(|(id, _)| id).collect();
            for chunk in gone.chunks(BATCH) {
                c.call_to_deleted_items(&format!(
                    "<m:DeleteItem DeleteType=\"MoveToDeletedItems\" {WHATEVER_IS_THERE}><m:ItemIds>{}</m:ItemIds></m:DeleteItem>",
                    item_ids(chunk)
                ))?;
            }
            Ok(())
        }
        // In place, as Outlook changes it (issue #392): Exchange keeps a subject of 255
        // characters at most, and the conversation its first one named.
        Op::SetSubject { key, subject, .. } => update(
            std::slice::from_ref(key),
            &format!(
                "<t:SetItemField><t:FieldURI FieldURI=\"item:Subject\"/><t:Message><t:Subject>{}</t:Subject></t:Message></t:SetItemField>",
                esc(&exchange_subject(subject))
            ),
        ),
        // An archive or retention policy tag: set on messages or on a folder, or taken off. A
        // message the server no longer has under that id (it moved it into the archive
        // meanwhile) is an error, not a change made here only: the engine says so and puts the
        // old tag back.
        Op::SetArchiveTag { keys, folder, tag, kind } => {
            if tag.as_deref().is_some_and(|t| !quatrelle_model::is_tag_id(t)) {
                return Err(NetError::No("that isn't one of the server's policy tags".into()));
            }
            let tag = tag.as_deref().map(esc);
            let el = if kind.is_archive() { "ArchiveTag" } else { "PolicyTag" };
            match folder {
                Some(path) => {
                    let id = st.mailbox(path)?.to_string();
                    let change = match &tag {
                        Some(t) => format!(
                            "<t:SetFolderField><t:FieldURI FieldURI=\"folder:{el}\"/><t:Folder><t:{el} IsExplicit=\"true\">{t}</t:{el}>\
                             </t:Folder></t:SetFolderField>"
                        ),
                        None => format!("<t:DeleteFolderField><t:FieldURI FieldURI=\"folder:{el}\"/></t:DeleteFolderField>"),
                    };
                    c.call_one(&format!(
                        "<m:UpdateFolder><m:FolderChanges><t:FolderChange><t:FolderId Id=\"{}\"/><t:Updates>{change}</t:Updates></t:FolderChange>\
                         </m:FolderChanges></m:UpdateFolder>",
                        esc(&id)
                    ))
                    .map(drop)
                }
                None => {
                    if ids(keys).len() < keys.len() {
                        return Err(NetError::No("a message is no longer in the mailbox under that name: the server moved it".into()));
                    }
                    let change = match &tag {
                        Some(t) => format!(
                            "<t:SetItemField><t:FieldURI FieldURI=\"item:{el}\"/><t:Message><t:{el} IsExplicit=\"true\">{t}</t:{el}>\
                             </t:Message></t:SetItemField>"
                        ),
                        None => format!("<t:DeleteItemField><t:FieldURI FieldURI=\"item:{el}\"/></t:DeleteItemField>"),
                    };
                    update(keys, &change)
                }
            }
        }
        Op::CreateFolder { path } => {
            let (parent, name) = split_path(st, path)?;
            c.call_one(&format!(
                "<m:CreateFolder><m:ParentFolderId>{}</m:ParentFolderId><m:Folders><t:Folder><t:FolderClass>IPF.Note</t:FolderClass>\
                 <t:DisplayName>{}</t:DisplayName></t:Folder></m:Folders></m:CreateFolder>",
                folder_ref(parent.as_deref()),
                esc(&name)
            ))
            .map(drop)
        }
        Op::RenameFolder { from, to } => {
            let mut id = st.mailbox(from)?.to_string();
            let (old_parent, _) = split_path(st, from)?;
            let (parent, name) = split_path(st, to)?;
            if parent != old_parent {
                not_into_itself(c, &id, parent.as_deref())?;
                let m = c.call_one(&format!(
                    "<m:MoveFolder><m:ToFolderId>{}</m:ToFolderId><m:FolderIds><t:FolderId Id=\"{}\"/></m:FolderIds></m:MoveFolder>",
                    folder_ref(parent.as_deref()),
                    esc(&id)
                ))?;
                if let Some(new) = m.find("FolderId").and_then(|f| f.attr("Id")) {
                    id = new.to_string();
                }
            }
            c.call_one(&format!(
                "<m:UpdateFolder><m:FolderChanges><t:FolderChange><t:FolderId Id=\"{}\"/><t:Updates><t:SetFolderField>\
                 <t:FieldURI FieldURI=\"folder:DisplayName\"/><t:Folder><t:DisplayName>{}</t:DisplayName></t:Folder></t:SetFolderField>\
                 </t:Updates></t:FolderChange></m:FolderChanges></m:UpdateFolder>",
                esc(&id),
                esc(&name)
            ))
            .map(drop)
        }
        Op::DeleteFolder { path } => {
            let id = st.mailbox(path)?.to_string();
            c.call_one(&format!(
                "<m:DeleteFolder DeleteType=\"MoveToDeletedItems\"><m:FolderIds><t:FolderId Id=\"{}\"/></m:FolderIds></m:DeleteFolder>",
                esc(&id)
            ))
            .map(drop)
        }
        Op::EmptyFolder { path } => {
            let id = st.mailbox(path)?.to_string();
            c.call_one(&format!(
                "<m:EmptyFolder DeleteType=\"SoftDelete\" DeleteSubFolders=\"false\"><m:FolderIds><t:FolderId Id=\"{}\"/></m:FolderIds></m:EmptyFolder>",
                esc(&id)
            ))
            .map(drop)
        }
        // The account's other calendars: folders of appointments under its Calendar, by the ids
        // the server gave them; the Calendar itself is never renamed or deleted from here.
        Op::CreateCalendar { name } => c
            .call_one(&format!(
                "<m:CreateFolder><m:ParentFolderId><t:DistinguishedFolderId Id=\"calendar\"/></m:ParentFolderId><m:Folders><t:CalendarFolder>\
                 <t:FolderClass>IPF.Appointment</t:FolderClass><t:DisplayName>{}</t:DisplayName></t:CalendarFolder></m:Folders></m:CreateFolder>",
                esc(name)
            ))
            .map(drop),
        Op::RenameCalendar { calendar, name } => {
            let id = own_calendar(calendar)?;
            c.call_one(&format!(
                "<m:UpdateFolder><m:FolderChanges><t:FolderChange><t:FolderId Id=\"{}\"/><t:Updates><t:SetFolderField>\
                 <t:FieldURI FieldURI=\"folder:DisplayName\"/><t:CalendarFolder><t:DisplayName>{}</t:DisplayName></t:CalendarFolder>\
                 </t:SetFolderField></t:Updates></t:FolderChange></m:FolderChanges></m:UpdateFolder>",
                esc(id),
                esc(name)
            ))
            .map(drop)
        }
        // Into Deleted Items with its appointments, as Outlook deletes one. Gone already (deleted
        // in Outlook meanwhile): what was asked is done.
        Op::DeleteCalendar { calendar } => {
            let id = own_calendar(calendar)?;
            let asked = c.call_one(&format!(
                "<m:DeleteFolder DeleteType=\"MoveToDeletedItems\"><m:FolderIds><t:FolderId Id=\"{}\"/></m:FolderIds></m:DeleteFolder>",
                esc(id)
            ));
            match asked {
                Err(e) if crate::gone(&e) => Ok(()),
                r => r.map(drop),
            }
        }
        // Outlook's calendar groups: navigation shortcuts in the Common Views folder
        // ([MS-OXOCFG] 2.2.9), read back after each write.
        Op::CreateCalendarGroup { name } => crate::ews_pim::create_calendar_group(c, name),
        Op::RenameCalendarGroup { group, name } => crate::ews_pim::rename_calendar_group(c, group, name),
        Op::DeleteCalendarGroup { group } => crate::ews_pim::delete_calendar_group(c, group),
        Op::MoveCalendarGroup { group, up } => crate::ews_pim::move_calendar_group(c, group, *up),
        Op::MoveCalendarToGroup { calendar, name, group } => crate::ews_pim::move_calendar_to_group(c, calendar, name, group),
    }
}

/// The folder of one of the account's other calendars (`ews:folder:<id>`); any other (its
/// Calendar, someone else's, a public folder's) refused without asking the server.
fn own_calendar(calendar: &str) -> Result<&str> {
    crate::ews_pim::own_folder(calendar).ok_or_else(|| NetError::No("only the account's other calendars are changed from here".into()))
}

/// The parent folder id (`None` at the top) and the leaf name of a folder path.
fn split_path(st: &State, path: &str) -> Result<(Option<String>, String)> {
    match path.rsplit_once('/') {
        Some((parent, leaf)) => Ok((Some(st.mailbox(parent)?.to_string()), utf7::decode(leaf))),
        None => Ok((None, utf7::decode(path))),
    }
}

/// Copy a folder and every folder in it (with their items) into `to`'s parent, as Outlook's
/// Copy Folder does (`CopyFolder`): the copy keeps the folder's name. Nothing is taken from it.
pub fn copy_folder(c: &Client, st: &State, from: &str, to: &str) -> Result<()> {
    let id = st.mailbox(from)?.to_string();
    let (parent, _) = split_path(st, to)?;
    not_into_itself(c, &id, parent.as_deref())?;
    c.call_one(&format!(
        "<m:CopyFolder><m:ToFolderId>{}</m:ToFolderId><m:FolderIds><t:FolderId Id=\"{}\"/></m:FolderIds></m:CopyFolder>",
        folder_ref(parent.as_deref()),
        esc(&id)
    ))
    .map(drop)
}

/// The most folders a destination's parents are followed through (a mailbox's tree is a few deep).
const MAX_DEPTH: usize = 64;

/// Refuse to put the folder `id` into `into` (its new parent's id; `None`: the top of the mail
/// folders) when that is the folder itself or a folder inside it — before anything is asked
/// that would change the server. The destination's parents are read on the server (`GetFolder`'s
/// `ParentFolderId`), whatever this computer's list says: another client may have moved a folder
/// since it was read. Exchange refuses such a copy itself; a server that leaves the check to its
/// clients is never asked it.
fn not_into_itself(c: &Client, id: &str, into: Option<&str>) -> Result<()> {
    let refused = || NetError::No("a folder can't go into itself or into a folder inside it".into());
    // The folder as the server names it now too (an id it gives may differ from the one kept).
    let mut own = vec![id.to_string()];
    if let Ok((now, _)) = folder_and_parent(c, &format!("<t:FolderId Id=\"{}\"/>", esc(id))) {
        own.push(now);
    }
    let mut at = folder_ref(into);
    let mut seen: Vec<String> = Vec::new();
    for depth in 0..MAX_DEPTH {
        let (this, parent) = match folder_and_parent(c, &at) {
            Ok(found) => found,
            // The destination itself must be read; past it, a folder the server won't show is
            // above the mail folders (the mailbox's own root).
            Err(e) if depth == 0 || matches!(e, NetError::Later(_)) => return Err(e),
            Err(_) => return Ok(()),
        };
        if own.contains(&this) {
            log::info!("ews: a folder asked to go into itself or a folder inside it, as the server has them now: refused");
            return Err(refused());
        }
        if seen.contains(&this) {
            return Ok(());
        }
        seen.push(this.clone());
        match parent.filter(|p| !p.is_empty() && *p != this) {
            Some(p) => at = format!("<t:FolderId Id=\"{}\"/>", esc(&p)),
            None => return Ok(()),
        }
    }
    Err(NetError::No("the destination's folders go too deep to be checked: nothing was copied or moved".into()))
}

/// A folder's id and its parent's (`folder`, a folder id element), as the server says them now.
fn folder_and_parent(c: &Client, folder: &str) -> Result<(String, Option<String>)> {
    let m = c.call_one(&format!(
        "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
         <t:FieldURI FieldURI=\"folder:ParentFolderId\"/></t:AdditionalProperties></m:FolderShape><m:FolderIds>{folder}</m:FolderIds></m:GetFolder>"
    ))?;
    let f = m.find("Folders").and_then(|f| f.kids.first()).ok_or_else(|| NetError::Protocol("the server didn't give the folder".into()))?;
    let id = f
        .child("FolderId")
        .and_then(|i| i.attr("Id"))
        .filter(|i| !i.is_empty())
        .ok_or_else(|| NetError::Protocol("a folder without an id".into()))?;
    Ok((id.to_string(), f.child("ParentFolderId").and_then(|p| p.attr("Id")).map(str::to_string)))
}

/// Store a draft in a folder.
pub fn append(c: &Client, st: &State, folder: &str, raw: &[u8]) -> Result<String> {
    c.create(raw, st.mailbox(folder)?, true)
}

/// Send a message. Exchange reads the recipients from the MIME source, so anyone only on the
/// envelope (Bcc) goes into a `Bcc:` header, which Exchange removes before delivery.
/// Its copy goes where `options` say (`chosen`: the server's id of the folder they name); `true` when
/// that folder isn't on the server any more, and it goes in Sent Items instead. The folder is looked for before the message goes, which
/// is asked of Exchange once only: whatever it answers about the copy, nothing sends it again.
pub fn send(c: &Client, chosen: Option<&str>, raw: &[u8], recipients: &[String], options: &SendOptions) -> Result<bool> {
    let raw = crate::exchange::delayed::with_bcc(raw, recipients)?;
    let receipt = options.delivery_receipt;
    match &options.copy {
        SentCopy::Usual => c.send_mime(&raw, receipt, CopyTo::SentItems).map(|()| false),
        SentCopy::None => c.send_mime(&raw, receipt, CopyTo::Nowhere).map(|()| false),
        SentCopy::Folder(_) => {
            let there = match chosen.map(|id| (id, c.counts(id))) {
                Some((id, Ok(_))) => Some(id),
                Some((_, Err(e))) if !crate::gone(&e) => return Err(e),
                _ => None,
            };
            if there.is_none() {
                log::info!("ews: the folder chosen for a sent copy is gone: Sent Items instead");
            }
            c.send_mime(&raw, receipt, there.map_or(CopyTo::SentItems, CopyTo::Folder)).map(|()| there.is_none())
        }
    }
}
