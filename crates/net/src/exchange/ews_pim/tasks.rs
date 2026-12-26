// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS tasks: the mailbox's Tasks folder ([MS-OXOTASK]), read as tasks and written back field
//! by field — a task changed here is updated in place (its item, its reminder and its history
//! in Outlook stay), a new one created, one deleted in Outlook meanwhile made again.
//!
//! A task's start and due dates have no time of day. Exchange gives them as a moment, local
//! midnight as UTC or midnight UTC depending on who wrote them; the nearest UTC midnight is the
//! day either way (as all-day appointments are read), and a day goes back as its UTC midnight.

use quatrelle_model::pim::{StoredTask, Task, TaskStatus, Tombstone};

use super::*;

mod repeating;

/// Outlook's "complete" flag (PidLidTaskComplete, [MS-OXOTASK] 2.2.2.2.20), what it ticks and
/// strikes a task through by. Exchange sets it with a Completed status but leaves it set when the
/// status goes back, so it's written both ways.
const TASK_COMPLETE: &str = "<t:ExtendedFieldURI DistinguishedPropertySetId=\"Task\" PropertyId=\"33052\" PropertyType=\"Boolean\"/>";

/// The day a task was done (PidLidTaskDateCompleted, 2.2.2.2.9): taken off a task no longer done.
const DATE_COMPLETED: &str = "<t:ExtendedFieldURI DistinguishedPropertySetId=\"Task\" PropertyId=\"33039\" PropertyType=\"SystemTime\"/>";

/// What else Outlook reads a task as done by: its flag marked complete, and when (PidTagFlagStatus,
/// PidTagFlagCompleteTime, [MS-OXOFLAG] 2.2.1.1 and 2.2.1.3), which a task oughtn't have but
/// Outlook may leave on one it ticked. They go from a task that isn't done, after its status: with
/// its "complete" flag and its day done taken off alone, Outlook's To-Do List still struck it
/// through (adapted from upstream 965cc01f).
const FLAG_MARKS: [&str; 2] = [
    r#"<t:ExtendedFieldURI PropertyTag="0x1090" PropertyType="Integer"/>"#,
    r#"<t:ExtendedFieldURI PropertyTag="0x1091" PropertyType="SystemTime"/>"#,
];

/// What a task is read with, besides all its properties: its categories, importance, reminder and
/// dates by name. A server may leave some out of `AllProperties` (grommunio gives neither the
/// categories, nor the importance, nor the reminder), and a task written back from such a read
/// took them off the server (every field is written). Exchange gives them either way.
pub(super) const TASK_FIELDS: &str = concat!(
    r#"<t:FieldURI FieldURI="item:Categories"/>"#,
    r#"<t:FieldURI FieldURI="item:Importance"/>"#,
    r#"<t:FieldURI FieldURI="item:ReminderIsSet"/>"#,
    r#"<t:FieldURI FieldURI="item:ReminderDueBy"/>"#,
    r#"<t:FieldURI FieldURI="task:StartDate"/>"#,
    r#"<t:FieldURI FieldURI="task:CompleteDate"/>"#
);

/// [`TASK_FIELDS`] and how it repeats, asked by its name as well: a server that refuses that field
/// is asked for the others alone.
pub(super) const TASK_FIELDS_AND_REPEAT: &str = concat!(
    r#"<t:FieldURI FieldURI="item:Categories"/>"#,
    r#"<t:FieldURI FieldURI="item:Importance"/>"#,
    r#"<t:FieldURI FieldURI="item:ReminderIsSet"/>"#,
    r#"<t:FieldURI FieldURI="item:ReminderDueBy"/>"#,
    r#"<t:FieldURI FieldURI="task:StartDate"/>"#,
    r#"<t:FieldURI FieldURI="task:CompleteDate"/>"#,
    r#"<t:FieldURI FieldURI="task:Recurrence"/>"#
);

/// The element that names a field in an update: EWS's own (`task:Status`), or a MAPI property.
pub(super) fn path(uri: &str) -> String {
    if uri.starts_with('<') { uri.to_string() } else { format!("<t:FieldURI FieldURI=\"{uri}\"/>") }
}

/// The day (since 1970) a task's date is.
fn day_of(text: &str) -> Option<i64> {
    quatrelle_jmap::utc_date(text.trim()).map(|t| (t + 43_200).div_euclid(86_400))
}

/// A task of the Tasks folder (`IPM.Task`; a task request or anything else is left out).
pub fn task_of(it: &El) -> Option<StoredTask> {
    let class = it.text_of("ItemClass").map(str::trim).unwrap_or("IPM.Task");
    if it.name != "Task" || !(class == "IPM.Task" || class.starts_with("IPM.Task.")) {
        return None;
    }
    let id = it.child("ItemId")?;
    let href = format!("task:{}", id.attr("Id")?);
    // Done as Outlook shows it, by its "complete" flag (EWS's IsComplete), even with the status
    // put back without it (as Quatrelle did before writing the flag too).
    let status = match it.text_of("Status").and_then(TaskStatus::named).unwrap_or_default() {
        _ if it.text_of("IsComplete").map(str::trim) == Some("true") => TaskStatus::Completed,
        status => status,
    };
    let percent = it.text_of("PercentComplete").and_then(|p| p.trim().parse::<f64>().ok()).map_or(0, |p| p.clamp(0.0, 100.0).round() as u8);
    let reminder = (it.text_of("ReminderIsSet") == Some("true")).then(|| it.text_of("ReminderDueBy").and_then(quatrelle_jmap::utc_date)).flatten();
    let categories = it
        .child("Categories")
        .map(|c| c.children("String").map(|s| s.text.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let (rrule, after_done, unread) = repeating::read(it);
    let task = Task {
        uid: href.clone(),
        subject: text(it, "Subject"),
        notes: it.text_of("Body").unwrap_or_default().replace("\r\n", "\n").trim_end().to_string(),
        start: it.text_of("StartDate").and_then(day_of),
        due: it.text_of("DueDate").and_then(day_of),
        completed: it.text_of("CompleteDate").and_then(day_of).filter(|_| status == TaskStatus::Completed),
        percent: if status == TaskStatus::Completed { 100 } else { percent.min(99) },
        status,
        importance: match it.text_of("Importance").map(str::trim) {
            Some("High") => 1,
            Some("Low") => -1,
            _ => 0,
        },
        reminder,
        categories,
        private: private_kind(it).is_some(),
        private_kind: private_kind(it).unwrap_or_default(),
        rrule,
        after_done,
        modified: it.text_of("LastModifiedTime").and_then(quatrelle_jmap::utc_date).unwrap_or(0),
        // Exchange keeps the message a task was made from in it, as a file: no link is read.
        message: String::new(),
        ..Default::default()
    };
    let cut = quatrelle_model::pim::tasks::TaskCut { recurrence: unread, ..Default::default() };
    Some(StoredTask { href, etag: id.attr("ChangeKey").unwrap_or("").to_string(), task, cut, ..Default::default() })
}

/// A task's fields in the order EWS's schema wants them (the item's, then the task's), each
/// with the field URI that names it in an update; the dates and categories it hasn't are
/// taken off an item being updated (`absent`).
pub(super) fn task_fields(t: &Task) -> (Vec<(&'static str, String)>, Vec<&'static str>) {
    let mut f = vec![
        ("item:Subject", format!("<t:Subject>{}</t:Subject>", esc(&t.subject))),
        ("item:Sensitivity", format!("<t:Sensitivity>{}</t:Sensitivity>", sensitivity(t.private, t.private_kind))),
        ("item:Body", format!("<t:Body BodyType=\"Text\">{}</t:Body>", esc(&t.notes))),
    ];
    let mut absent = Vec::new();
    if t.categories.is_empty() {
        absent.push("item:Categories");
    } else {
        let list: String = t.categories.iter().map(|c| format!("<t:String>{}</t:String>", esc(c))).collect();
        f.push(("item:Categories", format!("<t:Categories>{list}</t:Categories>")));
    }
    let importance = match t.importance {
        1.. => "High",
        ..0 => "Low",
        0 => "Normal",
    };
    f.push(("item:Importance", format!("<t:Importance>{importance}</t:Importance>")));
    if let Some(at) = t.reminder {
        f.push(("item:ReminderDueBy", format!("<t:ReminderDueBy>{}</t:ReminderDueBy>", utc(at))));
    }
    f.push(("item:ReminderIsSet", format!("<t:ReminderIsSet>{}</t:ReminderIsSet>", t.reminder.is_some())));
    let done = t.status == TaskStatus::Completed;
    f.push((TASK_COMPLETE, format!("<t:ExtendedProperty>{TASK_COMPLETE}<t:Value>{done}</t:Value></t:ExtendedProperty>")));
    if !done {
        absent.push(DATE_COMPLETED);
    }
    match t.due {
        Some(d) => f.push(("task:DueDate", format!("<t:DueDate>{}</t:DueDate>", utc(d.saturating_mul(86_400))))),
        None => absent.push("task:DueDate"),
    }
    f.push(("task:PercentComplete", format!("<t:PercentComplete>{}</t:PercentComplete>", t.percent.min(100))));
    match t.start {
        Some(d) => f.push(("task:StartDate", format!("<t:StartDate>{}</t:StartDate>", utc(d.saturating_mul(86_400))))),
        None => absent.push("task:StartDate"),
    }
    f.push(("task:Status", format!("<t:Status>{}</t:Status>", t.status.name())));
    (f, absent)
}

/// A new task in the folder `folder` names (the mailbox's Tasks, or another list's). Its
/// reminder's time is set again once it's made: a server may keep only that it has one when a
/// task is made (grommunio), and keeps the time an update sets; Exchange keeps it either way.
fn create_task(c: &Client, s: &StoredTask, folder: &str) -> Result<(String, String)> {
    let t = &s.task;
    let whole = StoredTask { task: t.clone(), changed: quatrelle_model::pim::tasks::CH_ALL, ..Default::default() };
    let body: String = repeating::fields_of(&whole)?.0.iter().map(|(_, x)| x.as_str()).collect();
    let (id, key) = c
        .call_one(&format!(
            "<m:CreateItem><m:SavedItemFolderId>{folder}</m:SavedItemFolderId>\
             <m:Items><t:Task>{body}</t:Task></m:Items></m:CreateItem>"
        ))
        .map(|m| new_id(&m))?;
    let Some(at) = t.reminder.filter(|_| !id.is_empty()) else { return Ok((id, key)) };
    let set = format!(
        "<m:UpdateItem ConflictResolution=\"AlwaysOverwrite\"><m:ItemChanges><t:ItemChange><t:ItemId Id=\"{}\"/><t:Updates>\
         <t:SetItemField>{}<t:Task><t:ReminderDueBy>{}</t:ReminderDueBy></t:Task></t:SetItemField></t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>",
        esc(&id),
        path("item:ReminderDueBy"),
        utc(at)
    );
    // The task is made: a time not set again is said, not a reason to make it twice.
    match c.call_one(&set) {
        Ok(m) => {
            let (new, newer) = new_id(&m);
            Ok((if new.is_empty() { id } else { new }, if newer.is_empty() { key } else { newer }))
        }
        Err(e) => {
            log::info!("{}: its reminder's time wasn't set again ({e})", t.subject);
            Ok((id, key))
        }
    }
}

/// A task changed field by field, over whatever the server has (as an appointment is when no
/// one is to be told): the item the answer names, and its version. One not done loses Outlook's flag marks of a done one ([`FLAG_MARKS`]); a
/// server that won't have them taken off takes the rest of the change without them.
fn update_task(c: &Client, id: &str, s: &StoredTask) -> Result<(String, String)> {
    let t = &s.task;
    let (fields, absent) = repeating::fields_of(s)?;
    let status = fields.iter().any(|(uri, _)| *uri == "task:Status");
    let delete = |uri: &str| format!("<t:DeleteItemField>{}</t:DeleteItemField>", path(uri));
    let mut updates: String = fields.iter().map(|(uri, x)| format!("<t:SetItemField>{}<t:Task>{x}</t:Task></t:SetItemField>", path(uri))).collect();
    updates.extend(absent.into_iter().map(delete));
    // Nothing of what changed is kept there.
    if updates.is_empty() {
        return Ok((id.to_string(), s.etag.clone()));
    }
    let marks: String = if t.status == TaskStatus::Completed || !status { String::new() } else { FLAG_MARKS.into_iter().map(delete).collect() };
    // Deleted on the server: said as such (`NetError::Gone`).
    let send = |marks: &str| {
        super::push::call_item(
            c,
            &format!(
                "<m:UpdateItem ConflictResolution=\"AlwaysOverwrite\"><m:ItemChanges><t:ItemChange><t:ItemId Id=\"{}\"/>\
                 <t:Updates>{updates}{marks}</t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>",
                esc(id)
            ),
        )
    };
    let sent = match send(&marks) {
        Err(x) if !marks.is_empty() && crate::ews::property_refused(&x) => {
            log::info!("{}: the server keeps a task's flag marks for itself ({x}); the change goes without them", t.subject);
            send("")
        }
        r => r,
    };
    sent.map(|m| {
        let (new, key) = new_id(&m);
        (if new.is_empty() { id.to_string() } else { new }, key)
    })
}

/// Task `s`, item `id` on the server: changed field by field when it changed here, then moved to
/// its list's folder when it was moved here ([`Pim::task_moves`]) — the item itself, with all of
/// it (how it repeats, its files, the day it was done). Its item and the list it's in there: a
/// move refused once it's changed is said in `errors` and waits for the next sync. What the server
/// made of its own of one that repeats is to be read (`again`).
fn send_task(
    c: &Client,
    pim: &Pim,
    s: &StoredTask,
    id: &str,
    errors: &mut Vec<String>,
    again: &mut Vec<Tombstone>,
) -> Result<(String, String, String)> {
    let (mut id, mut etag) = (id.to_string(), s.etag.clone());
    if s.dirty {
        let there = pim.task_moves.get(&s.href).unwrap_or(&s.list);
        let sent = if repeating::completes(s) {
            repeating::complete(c, s, &id, &super::task_folders::folder_of(there), errors)?
        } else {
            let sent = repeating::send(c, &id, s)?;
            if s.changed & quatrelle_model::pim::tasks::CH_REPEAT != 0 {
                repeating::check_kept(c, s, &sent.id, errors);
            }
            sent
        };
        (id, etag) = (sent.id, sent.etag);
        // In the list it was in: the copy isn't moved.
        again.extend(sent.made.map(|made| Tombstone { href: format!("task:{made}"), calendar: there.clone(), ..Default::default() }));
    }
    let Some(there) = pim.task_moves.get(&s.href).filter(|there| **there != s.list) else { return Ok((id, etag, s.list.clone())) };
    match super::move_item(c, &id, &super::task_folders::folder_of(&s.list)) {
        Ok((new, key)) if !new.is_empty() => Ok((new, key, s.list.clone())),
        Ok(_) => Ok((id, etag, s.list.clone())),
        Err(e) if s.dirty && !matches!(e, NetError::Gone(_)) => {
            errors.push(format!("{}: {e}", s.task.subject));
            Ok((id, etag, there.clone()))
        }
        Err(e) => Err(e),
    }
}

/// Tasks: the lists made, renamed or deleted here first, then what changed here goes up (each
/// new task into its list's folder), then the Tasks folder and the other lists are read by
/// their changes (`refused`: deletions refused, to read again). A mailbox without a Tasks folder
/// keeps tasks on this computer.
pub(super) fn read_tasks(c: &Client, pim: &Pim, refused: &[Tombstone], out: &mut DavSync) {
    super::task_folders::apply_changes(c, pim, out);
    // Items to read again whatever changed: deletions refused, and series done, on the server as
    // they are after.
    let mut again: Vec<Tombstone> = refused.to_vec();
    for s in pim.tasks.iter().filter(|s| s.dirty || pim.task_moves.contains_key(&s.href)) {
        let r = match s.href.strip_prefix("task:") {
            Some(id) => send_task(c, pim, s, id, &mut out.errors, &mut again),
            None => create_task(c, s, &super::task_folders::folder_of(&s.list)).map(|(id, etag)| {
                repeating::check_kept(c, s, &id, &mut out.errors);
                (id, etag, s.list.clone())
            }),
        };
        match r {
            // Deleted in Outlook meanwhile: the server wins, as for appointments (the owner's
            // decision, 03/11; it was made again); the engine lets it go here too, and says so.
            Err(NetError::Gone(why)) if !s.href.is_empty() => {
                log::info!("{}: deleted on the server ({why}); the change made here is dropped", s.task.subject);
                out.gone_tasks.push(s.href.clone());
            }
            Ok((id, etag, list)) => {
                // One that repeats, as the server has it now: it may have gone on. And one changed only in what the
                // server doesn't keep: nothing was sent, so its changes won't name it, and it's taken off as sent.
                let nothing_sent = !s.href.is_empty() && s.dirty && repeating::fields_of(s).is_ok_and(|(set, off)| set.is_empty() && off.is_empty());
                if nothing_sent || s.task.rrule.is_some() || s.cut.recurrence || s.was.as_deref().is_some_and(|w| w.rrule.is_some()) {
                    again.push(Tombstone { href: format!("task:{id}"), calendar: list.clone(), ..Default::default() });
                }
                out.pushed_tasks.push(StoredTask { href: format!("task:{id}"), etag, task: s.task.clone(), dirty: false, list, ..Default::default() })
            }
            Err(x) => out.errors.push(format!("{}: {x}", s.task.subject)),
        }
    }
    match super::changes::tasks_read(c, pim, &super::task_folders::again_in(&again, "")) {
        Ok((mut list, state)) => {
            out.task_lists = super::task_folders::read_all(c, pim, &again, &mut list);
            out.tasks = Some(list);
            out.tasks_state = state;
        }
        Err(e) => log::info!("no Tasks folder: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ews::parse;

    #[test]
    fn a_task_reads_as_outlook_wrote_it() {
        // As Exchange gives one Outlook wrote in Paris: its dates as local midnight in UTC.
        let doc = parse(
            "<t:Task><t:ItemId Id=\"T1\" ChangeKey=\"k1\"/><t:ItemClass>IPM.Task</t:ItemClass><t:Subject>Devis Martin</t:Subject>\
             <t:Sensitivity>Private</t:Sensitivity><t:Body BodyType=\"Text\">Relancer\r\nvendredi</t:Body>\
             <t:Categories><t:String>Clients</t:String></t:Categories><t:Importance>High</t:Importance>\
             <t:ReminderDueBy>2026-10-27T08:00:00Z</t:ReminderDueBy><t:ReminderIsSet>true</t:ReminderIsSet>\
             <t:DueDate>2026-10-26T23:00:00Z</t:DueDate><t:PercentComplete>25</t:PercentComplete>\
             <t:StartDate>2026-10-25T22:00:00Z</t:StartDate><t:Status>InProgress</t:Status></t:Task>",
        );
        let s = task_of(&doc.kids[0]).unwrap();
        let t = &s.task;
        let day = |y, m, d| quatrelle_model::dates::days_from_civil(y, m, d);
        assert_eq!((s.href.as_str(), s.etag.as_str(), t.uid.as_str()), ("task:T1", "k1", "task:T1"));
        assert_eq!((t.subject.as_str(), t.notes.as_str()), ("Devis Martin", "Relancer\nvendredi"));
        assert_eq!((t.due, t.start), (Some(day(2026, 10, 27)), Some(day(2026, 10, 26))));
        assert_eq!((t.status, t.percent, t.importance, t.private), (TaskStatus::InProgress, 25, 1, true));
        assert_eq!(t.reminder, quatrelle_jmap::utc_date("2026-10-27T08:00:00Z"));
        assert_eq!(t.categories, ["Clients"]);
        // Midnight UTC is the same day; a task request or a message isn't a task.
        let utc = parse(
            "<t:Task><t:ItemId Id=\"T2\"/><t:Subject>x</t:Subject><t:DueDate>2026-10-27T00:00:00Z</t:DueDate><t:Status>Completed</t:Status></t:Task>",
        );
        let done = task_of(&utc.kids[0]).unwrap().task;
        assert_eq!((done.due, done.percent, done.reminder), (Some(day(2026, 10, 27)), 100, None));
        // Ticked in Outlook, whatever its status says: done, as Outlook shows it.
        let ticked = parse("<t:Task><t:ItemId Id=\"T4\"/><t:IsComplete>true</t:IsComplete><t:Status>NotStarted</t:Status></t:Task>");
        let ticked = task_of(&ticked.kids[0]).unwrap().task;
        assert_eq!((ticked.status, ticked.percent), (TaskStatus::Completed, 100));
        let request = parse("<t:Task><t:ItemId Id=\"T3\"/><t:ItemClass>IPM.TaskRequest</t:ItemClass></t:Task>");
        assert!(task_of(&request.kids[0]).is_none());
        assert!(task_of(&parse("<t:Message><t:ItemId Id=\"M\"/></t:Message>").kids[0]).is_none());
    }

    #[test]
    fn a_tasks_fields_follow_the_schema() {
        let due = quatrelle_model::dates::days_from_civil(2026, 10, 27);
        let t = Task { subject: "A & B".into(), due: Some(due), status: TaskStatus::Completed, percent: 100, ..Default::default() };
        let (fields, absent) = task_fields(&t);
        let names: Vec<&str> = fields.iter().map(|(u, _)| *u).collect();
        assert_eq!(
            names,
            [
                "item:Subject",
                "item:Sensitivity",
                "item:Body",
                "item:Importance",
                "item:ReminderIsSet",
                TASK_COMPLETE,
                "task:DueDate",
                "task:PercentComplete",
                "task:Status"
            ]
        );
        assert_eq!(absent, ["item:Categories", "task:StartDate"]);
        assert!(fields[0].1.contains("A &amp; B"));
        assert!(fields[5].1.ends_with("<t:Value>true</t:Value></t:ExtendedProperty>"), "{}", fields[5].1);
        assert_eq!(fields[6].1, "<t:DueDate>2026-10-27T00:00:00Z</t:DueDate>");
        // Not done: the flag goes down and the day it was done goes.
        let (fields, absent) = task_fields(&Task { status: TaskStatus::NotStarted, ..t });
        assert!(fields[5].1.ends_with("<t:Value>false</t:Value></t:ExtendedProperty>"), "{}", fields[5].1);
        assert_eq!(absent, ["item:Categories", DATE_COMPLETED, "task:StartDate"]);
    }
}
