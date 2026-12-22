// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS calendars: the appointments changed here, sent to the server — new ones created, changed
//! ones updated field by field, an occurrence changed on its own through the occurrence's own
//! item — and the guests told when the change asks for it; invitations answered as Outlook
//! answers them, by the server.

use super::events::{appointment, guests_written};
use super::*;

mod guests;

/// The guests of the server's copy of a meeting (`theirs`) a list written from `e` keeps, as
/// written back, every list together ([`guests`]).
pub(super) fn guests_kept(theirs: &El, e: &CalEvent, me: &str, as_read: bool) -> String {
    guests::Kept::of(theirs, e, me, as_read).written()
}

/// Send every appointment changed here, noting each one's item on the server in `out`.
pub(super) fn push_events(c: &Client, pim: &Pim, out: &mut DavSync) {
    for e in pim.events.iter().filter(|e| e.dirty) {
        // The series of an occurrence found gone already: it goes with it, said once.
        if e.event.recurrence_id.is_some() && e.href.is_empty() && series_of(pim, out, e).is_some_and(|(h, _)| out.gone_events.contains(&h)) {
            continue;
        }
        // An answer to an invitation: given by the server on the meeting it placed in the
        // calendar; one not in the calendar here yet waits for it to be read
        // ([`answer_pending`]). Never created as an appointment of the user's own: that made a
        // second copy of the meeting, with the user as its organizer.
        if let Some(answer) = &e.respond {
            match e.event.recurrence_id {
                None if !e.href.is_empty() => note_answer(out, e, answer, respond_item(c, &e.href, answer, e)),
                None => {}
                Some(at) => answer_occurrence(c, pim, out, e, at, answer),
            }
            continue;
        }
        let owner = quatrelle_model::pim::shared_calendar_owner(&e.calendar);
        // One of the account's other calendars: made in its folder, and kept there.
        let own = own_folder(&e.calendar);
        // The server is asked to tell the guests only when the appointment goes with some: asked
        // to send to no one (the user alone, as Exchange lists the organizer), it refuses.
        let guests = guests_written(&e.event, c.email());
        let notify = e.notify && !guests.is_empty();
        // The item a change goes to, if there's one already: the appointment's, or its series'.
        let mut item = e.href.clone();
        let r = match e.event.recurrence_id.filter(|_| e.href.is_empty()) {
            // One occurrence of a series, changed on its own: the occurrence's item is asked for
            // by its place in the series, then changed as any appointment is.
            Some(at) => match series_of(pim, out, e) {
                Some((master_id, master)) => {
                    item.clone_from(&master_id);
                    occurrence_item_id(c, &master_id, &master, at)
                        .and_then(|(id, key)| update_item(c, &id, &key, &e.event, notify, e.teams_meeting_taken_off))
                }
                None => Err(NetError::No("the series isn't on the server yet".into())),
            },
            None if e.href.is_empty() => create_item(c, owner, own, &e.event, notify),
            None => update_item(c, &e.href, &e.etag, &e.event, notify, e.teams_meeting_taken_off),
        };
        match r {
            // Deleted on the server meanwhile (a "test" appointment, 03/11, refused at every sync):
            // the server wins; the engine lets it go here too, and says so.
            Err(NetError::Gone(why)) if !item.is_empty() => {
                log::info!("{}: deleted on the server ({why}); the change made here is dropped", e.event.summary);
                if !out.gone_events.contains(&item) {
                    out.gone_events.push(item);
                }
            }
            // Someone else's event stays in their calendar.
            Ok(Saved { href, etag, untold, guests_kept }) => {
                // Saved, but the server wouldn't send to its guests: said once, not tried again.
                if let Some(why) = untold {
                    out.errors.push(format!("{}: saved, but the server wouldn't tell the guests ({}): {why}", e.event.summary, some_names(&guests)));
                }
                if guests_kept {
                    out.errors.push(format!("{}: its guests were changed on the server meanwhile; those taken off here stay there", e.event.summary));
                }
                // The days taken out of a series: its fields say nothing of them, each occurrence
                // is deleted, those the user cancelled with their guests told by the server. One
                // that couldn't be comes back at the next read, and is said.
                if e.event.recurrence_id.is_none() {
                    let told: Vec<i64> = pim.cancel_occurrences.iter().filter(|(uid, _)| *uid == e.event.uid).map(|(_, at)| *at).collect();
                    let r = delete_days_out(c, &href, &e.event, &told);
                    if let Some(x) = r.told {
                        out.errors.push(format!(
                            "{}: an occurrence couldn't be cancelled on the server; it stays, and its guests weren't told: {x}",
                            e.event.summary
                        ));
                    }
                    if let Some(x) = r.others {
                        out.errors.push(format!("{}: a day taken out of it couldn't be deleted on the server: {x}", e.event.summary));
                    }
                }
                out.pushed_events.push(StoredEvent {
                    calendar: if owner.is_some() || own.is_some() { e.calendar.clone() } else { CALENDAR.into() },
                    href,
                    etag,
                    event: e.event.clone(),
                    dirty: false,
                    notify: false,
                    respond: None,
                    changed_too: false,
                    teams_meeting_taken_off: false,
                    talk_link_taken_off: false,
                    proposed: None,
                    reply: Default::default(),
                });
            }
            // A field the server won't let be set on this item: sent again, it's refused again,
            // at every sync (issue #312). Said once, with the field the server names, and given
            // up: the server's copy, read in this sync, is kept.
            // The same for a change the server refuses for want of rights (a colleague's
            // appointment in a calendar the user may only read): refused again at every sync, it
            // stayed stuck here for good. (A new one refused so is said, and tried again.)
            Err(x) if crate::ews::property_refused(&x) || (!item.is_empty() && crate::ews::access_denied(&x)) => {
                out.refused_changes.push(quatrelle_model::pim::RefusedChange::of(e));
                out.errors.push(format!("{}: {x}; the server's copy is kept", e.event.summary));
            }
            Err(x) => out.errors.push(format!("{}: {x}", e.event.summary)),
        }
    }
}

/// Answers to invitations whose meeting wasn't in the calendar here yet: found in the calendar
/// just read, or kept as it was (by the invitation's UID, or Exchange's `UID#start` for a single one), and
/// answered there; an occurrence's too, when the user has it alone. Not found yet: tried again at
/// the next sync.
pub(super) fn answer_pending(c: &Client, pim: &Pim, out: &mut DavSync) {
    for e in pim.events.iter().filter(|e| e.dirty && e.href.is_empty() && e.event.recurrence_id.is_none()) {
        let Some(answer) = &e.respond else { continue };
        // Just read, or (the calendar read by its changes) kept here as it was.
        let kept = pim.events.iter().filter(|x| !x.href.is_empty() && out.kept.contains(&x.href));
        let found = out
            .events
            .iter()
            .chain(kept)
            .find(|x| x.calendar == CALENDAR && x.event.recurrence_id.is_none() && quatrelle_model::pim::same_meeting(&x.event.uid, &e.event.uid))
            .map(|x| x.href.clone());
        if let Some(href) = found {
            note_answer(out, e, answer, respond_item(c, &href, answer, e));
        }
    }
    // An occurrence answered with no series here: the user invited to that occurrence alone, it
    // has an appointment of its own (`Single`, the series' UID kept), answered there once read.
    for e in pim.events.iter().filter(|e| e.dirty && e.href.is_empty()) {
        let (Some(answer), Some(at)) = (&e.respond, e.event.recurrence_id) else { continue };
        if series_of(pim, out, e).is_some() {
            continue;
        }
        let kept = pim.events.iter().filter(|x| !x.href.is_empty() && out.kept.contains(&x.href));
        let found = out
            .events
            .iter()
            .chain(kept)
            .find(|x| {
                x.calendar == CALENDAR
                    && x.event.recurrence_id.is_none()
                    && x.event.rrule.is_none()
                    && quatrelle_model::pim::same_meeting(&x.event.uid, &e.event.uid)
                    && (x.event.start == e.event.start || x.event.start == at)
            })
            .map(|x| x.href.clone());
        if let Some(href) = found {
            note_answer(out, e, answer, respond_item(c, &href, answer, e));
        }
    }
}

/// An answer to one occurrence of a series: given on the occurrence's own item, as Outlook gives
/// it (asked for by its place in the series when it isn't kept here), so the server tells the
/// organizer of that occurrence alone. The series not on the server yet: tried again at the next
/// sync.
fn answer_occurrence(c: &Client, pim: &Pim, out: &mut DavSync, e: &StoredEvent, at: i64, answer: &str) {
    let item = if !e.href.is_empty() {
        Ok(e.href.clone())
    } else if let Some((master_id, master)) = series_of(pim, out, e) {
        occurrence_item_id(c, &master_id, &master, at).map(|(id, _)| id)
    } else {
        return;
    };
    note_answer(out, e, answer, item.and_then(|id| respond_item(c, &id, answer, e)));
}

/// What came of answering an invitation, in `out`: given; refused (the engine sends it again at
/// the next sync, and refused again, says so once and lets it go, rather than send it at every
/// sync); or not now, tried again at the next sync.
fn note_answer(out: &mut DavSync, e: &StoredEvent, answer: &str, r: Result<()>) {
    match r {
        Ok(()) => {
            out.answers_given.push(quatrelle_model::pim::AnswerGiven {
                uid: e.event.uid.clone(),
                at: e.event.recurrence_id,
                answer: answer.to_string(),
                reply: e.reply.clone(),
                proposed: e.proposed,
            });
            match e.event.recurrence_id {
                Some(at) => out.responded_at.push((e.event.uid.clone(), at, answer.to_string())),
                None => out.responded.push((e.event.uid.clone(), answer.to_string())),
            }
        }
        Err(NetError::No(why)) => {
            log::warn!("{}: the server refused the answer: {why}", e.event.summary);
            out.refused_answers.push((e.event.uid.clone(), why));
        }
        Err(x) => out.errors.push(format!("{}: {x}", e.event.summary)),
    }
}

/// Answer an invitation (`ACCEPTED`, `TENTATIVE`, `DECLINED`) on the meeting's item: the server
/// updates the meeting in the calendar (a declined one leaves it) and sends the organizer the
/// answer, as Outlook's buttons do, with the user's words when `e` has some
/// ([`StoredEvent::reply`]). One the organizer isn't to be told of, or with a new time proposed
/// (mailed to them instead), the server keeps without sending it (`SaveOnly`): what it would have
/// sent is filed in Deleted Items rather than Drafts, where Exchange leaves it otherwise, to be
/// sent by mistake.
fn respond_item(c: &Client, id: &str, answer: &str, e: &StoredEvent) -> Result<()> {
    let kind = match answer {
        "ACCEPTED" => "AcceptItem",
        "TENTATIVE" => "TentativelyAcceptItem",
        "DECLINED" => "DeclineItem",
        other => return Err(NetError::No(format!("no answer `{other}`"))),
    };
    let quiet = e.proposed.is_some() || e.reply.quiet;
    let (disposition, filed) = if quiet {
        ("SaveOnly", "<m:SavedItemFolderId><t:DistinguishedFolderId Id=\"deleteditems\"/></m:SavedItemFolderId>")
    } else {
        ("SendAndSaveCopy", "")
    };
    // The schema's order: the words, then what they answer.
    let note = if quiet || e.reply.note.is_empty() { String::new() } else { format!("<t:Body BodyType=\"Text\">{}</t:Body>", esc(&e.reply.note)) };
    c.call_one(&format!(
        "<m:CreateItem MessageDisposition=\"{disposition}\">{filed}<m:Items><t:{kind}>{note}<t:ReferenceItemId Id=\"{}\"/></t:{kind}></m:Items></m:CreateItem>",
        esc(id)
    ))
    .map(drop)
}

/// Whether an answer's code says the item itself isn't on the server (deleted there): not a
/// folder not found (`ErrorFolderNotFound`: a colleague's calendar no longer shared), which
/// stays an error.
pub(crate) fn item_gone_code(code: &str) -> bool {
    code.trim() == "ErrorItemNotFound"
}

/// An answer about an item the server no longer has: `NetError::Gone`.
fn gone(m: &El) -> Result<()> {
    let code = m.text_of("ResponseCode").unwrap_or_default();
    if m.attr("ResponseClass") == Some("Error") && item_gone_code(code) {
        let text = crate::ews::plain_words(m.text_of("MessageText").unwrap_or_default()).trim();
        return Err(NetError::Gone(crate::ews::masked(if text.is_empty() { code.trim() } else { text })));
    }
    Ok(())
}

/// One operation on one item ([`Client::call_one`]), the item not found said as
/// `NetError::Gone`.
pub(super) fn call_item(c: &Client, body: &str) -> Result<El> {
    let doc = c.call(body)?;
    let m = crate::ews::messages(&doc).first().map(|m| (*m).clone()).ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
    gone(&m)?;
    crate::ews::check_message(&m)?;
    Ok(m)
}

/// Most days taken out of a series asked about at each change of it, the latest first.
const DAYS_OUT_MAX: usize = 200;

/// What the server answers for an occurrence it took out of its series already.
const DELETED_ALREADY: &str = "ErrorCalendarOccurrenceIsDeletedFromRecurrence";

/// What the server refused of a series' days taken out: of those cancelled with their guests
/// told (each stays, nobody told), and of the others.
#[derive(Default)]
struct DaysRefused {
    told: Option<NetError>,
    others: Option<NetError>,
}

/// The days taken out of series `master` (its item `id`) deleted on the server, each occurrence
/// asked for by its place in the series (days taken out counted, as for [`occurrence_item_id`]):
/// one the server took out already is done. Those in `told` are cancelled as they're deleted,
/// the server telling their guests (as Outlook's Send Cancellation: one mailed from here was a
/// message with a file, which grommunio's guests' calendars never took in); the others go
/// telling no one. One refused stays, never tried the other way. The first refusal of each.
fn delete_days_out(c: &Client, id: &str, master: &CalEvent, told: &[i64]) -> DaysRefused {
    let mut refused = DaysRefused::default();
    let Some(last) = master.exdates.iter().max().filter(|_| master.rrule.is_some()) else { return refused };
    let starts = quatrelle_model::ical::starts(master, last.saturating_add(1));
    let mut days: Vec<i64> = master.exdates.clone();
    days.sort_unstable_by(|a, b| b.cmp(a));
    days.dedup();
    let asked: Vec<(bool, usize)> =
        days.iter().filter_map(|at| Some((told.contains(at), starts.iter().position(|s| s == at)?))).take(DAYS_OUT_MAX).collect();
    if asked.is_empty() {
        return refused;
    }
    let places: String = asked
        .iter()
        .map(|(_, i)| format!("<t:OccurrenceItemId RecurringMasterId=\"{}\" InstanceIndex=\"{}\"/>", esc(id), i.saturating_add(1)))
        .collect();
    let doc = match c
        .call(&format!("<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape></m:ItemShape><m:ItemIds>{places}</m:ItemIds></m:GetItem>"))
    {
        Ok(doc) => doc,
        Err(e) => {
            // Not asked: none deleted, none told.
            if told.is_empty() {
                refused.others = Some(e);
            } else {
                refused.told = Some(e);
            }
            return refused;
        }
    };
    // The server answers in the order asked.
    let (mut loud, mut quiet) = (String::new(), String::new());
    for (m, (tell, _)) in crate::ews::messages(&doc).into_iter().zip(&asked) {
        if m.text_of("ResponseCode").is_some_and(|code| code.trim() == DELETED_ALREADY) {
            continue;
        }
        let slot = if *tell { &mut refused.told } else { &mut refused.others };
        match crate::ews::check_message(m) {
            Ok(()) => match new_id(m) {
                (occurrence, _) if !occurrence.is_empty() => {
                    (if *tell { &mut loud } else { &mut quiet }).push_str(&format!("<t:ItemId Id=\"{}\"/>", esc(&occurrence)));
                }
                _ => {}
            },
            Err(e) => {
                slot.get_or_insert(e);
            }
        }
    }
    for (items, send, slot) in [(loud, "SendToAllAndSaveCopy", &mut refused.told), (quiet, "SendToNone", &mut refused.others)] {
        if items.is_empty() {
            continue;
        }
        if let Err(e) = c.call_all_present(&format!(
            "<m:DeleteItem DeleteType=\"MoveToDeletedItems\" SendMeetingCancellations=\"{send}\"><m:ItemIds>{items}</m:ItemIds></m:DeleteItem>"
        )) {
            slot.get_or_insert(e);
        }
    }
    refused
}

/// The item on the server of the series an occurrence `e` is of, and the series itself: as kept
/// here, or as just created. The series of the occurrence's own calendar: a meeting is under one
/// UID in the user's calendar and in each colleague's opened here, and the user's occurrence
/// asked of a colleague's series was refused (`ErrorAccessDenied`) at every sync. One stored in
/// another of the user's own calendars only when that calendar has none.
fn series_of(pim: &Pim, out: &DavSync, e: &StoredEvent) -> Option<(String, CalEvent)> {
    let theirs = |calendar: &str| quatrelle_model::pim::shared_calendar_owner(calendar).is_some() || calendar.starts_with("public:");
    let series = || {
        pim.events
            .iter()
            .chain(out.pushed_events.iter())
            .filter(|m| m.event.uid == e.event.uid && m.event.recurrence_id.is_none() && !m.href.is_empty())
    };
    series()
        .rfind(|m| m.calendar == e.calendar)
        .or_else(|| series().rfind(|m| !theirs(&m.calendar) && !theirs(&e.calendar)))
        .map(|m| (m.href.clone(), m.event.clone()))
}

/// An appointment saved on the server: its item and change key, and the server's words when it
/// wouldn't send to the guests (the change saved telling no one instead).
struct Saved {
    href: String,
    etag: String,
    untold: Option<String>,
    /// Guests missing here kept on the server, its copy changed since it was read ([`guests`]).
    guests_kept: bool,
}

/// What Exchange answers a meeting it won't send for its recipients: none left, or one it won't
/// take.
const RECIPIENT_ERRORS: [&str; 2] = ["ErrorInvalidRecipients", "ErrorMissingRecipients"];

/// Most guests named in a message.
const NAMES_SHOWN: usize = 3;

/// A few of the names, then how many more.
fn some_names(names: &[&str]) -> String {
    let shown = names.iter().take(NAMES_SHOWN).copied().collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(NAMES_SHOWN) {
        0 => shown,
        n => format!("{shown} and {n} others"),
    }
}

/// Whether a refusal is for the recipients: by its code, or (the on-premises server's code was
/// never seen, only its words) by its text speaking of recipients.
fn refuses_recipients(code: &str, text: &str) -> bool {
    RECIPIENT_ERRORS.contains(&code.trim()) || text.to_ascii_lowercase().contains("recipient")
}

/// One request that may ask the server to send a meeting (`sending`): a refusal for its
/// recipients comes back as `Ok(Err(the server's words))`, for the change to be saved telling no
/// one. Not asked to send, no refusal is one for recipients.
fn call_sending(c: &Client, body: &str, sending: bool) -> Result<std::result::Result<El, String>> {
    let doc = c.call(body)?;
    let m = crate::ews::messages(&doc).first().map(|m| (*m).clone()).ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
    let (code, text) = (m.text_of("ResponseCode").unwrap_or_default(), crate::ews::plain_words(m.text_of("MessageText").unwrap_or_default()));
    gone(&m)?;
    if sending && m.attr("ResponseClass") == Some("Error") && refuses_recipients(code, text) {
        let why = if text.trim().is_empty() { code } else { text };
        return Ok(Err(crate::ews::masked(why.trim())));
    }
    crate::ews::check_message(&m)?;
    Ok(Ok(m))
}

/// A refusal for recipients when the guests were to be told: logged, and the change made
/// again (`again`, telling no one); otherwise the answer as it came.
fn or_untold(
    summary: &str,
    first: Result<std::result::Result<El, String>>,
    again: impl FnOnce() -> Result<std::result::Result<El, String>>,
) -> Result<(El, Option<String>)> {
    match first? {
        Ok(m) => Ok((m, None)),
        Err(why) => {
            log::info!("{summary}: {why}; saved without telling the guests");
            let m = again()?.map_err(NetError::No)?;
            Ok((m, Some(why)))
        }
    }
}

/// A new appointment, in this mailbox's calendar (or `own`, another of its calendar folders) or
/// someone else's; the guests invited by the server when asked (`notify`, as Outlook's Send),
/// else told nothing. One the server won't send for its recipients is made all the same, telling
/// no one.
fn create_item(c: &Client, owner: Option<&str>, own: Option<&str>, e: &CalEvent, notify: bool) -> Result<Saved> {
    let body: String = event_fields(e, c.email()).iter().map(|(_, x)| x.as_str()).collect();
    let folder = match own {
        Some(id) => format!("<t:FolderId Id=\"{}\"/>", esc(id)),
        None => calendar_folder(owner.map(|o| c.address_of(o)).as_deref()),
    };
    let call = |send: &str| {
        call_sending(
            c,
            &format!(
                "<m:CreateItem SendMeetingInvitations=\"{send}\"><m:SavedItemFolderId>{folder}</m:SavedItemFolderId>\
                 <m:Items><t:CalendarItem>{body}</t:CalendarItem></m:Items></m:CreateItem>"
            ),
            send != "SendToNone",
        )
    };
    let first = call(if notify { "SendToAllAndSaveCopy" } else { "SendToNone" });
    let (m, untold) = or_untold(&e.summary, first, || call("SendToNone"))?;
    let (href, etag) = new_id(&m);
    Ok(Saved { href, etag, untold, guests_kept: false })
}

/// An appointment changed, field by field. Asked to tell the guests (`notify`), the server
/// sends the update to all of them and keeps a copy, as Outlook's "Send update" does — on the
/// item as last seen (its change key), so a change made meanwhile isn't overwritten unseen;
/// otherwise the change goes in over whatever is there, telling no one. One the server won't
/// send for its recipients goes in all the same, telling no one. `teams_meeting_taken_off`: the
/// change takes the Teams meeting out of an appointment that had one ([`updates`]).
fn update_item(c: &Client, id: &str, change_key: &str, e: &CalEvent, notify: bool, teams_meeting_taken_off: bool) -> Result<Saved> {
    // As Outlook writes only what was changed: the item's copy is read, and only the fields that
    // differ from it go (issue #312). Every field went, whatever was changed: a reminder set here
    // rewrote the rule and times, which Exchange won't let be set on some items, and a rule set
    // again makes a series anew, without its changed occurrences (grommunio). A copy that can't
    // be read gets every field, as before.
    let theirs = server_copy(c, id);
    let there = theirs.as_ref().and_then(appointment);
    // The guests it lists that a list written from here keeps ([`guests`]): its copy is the one
    // read while its change key is the one kept here.
    let as_read = change_key.is_empty() || theirs.as_ref().is_some_and(|t| new_id(t).1 == change_key);
    let listed = theirs.as_ref().map(|t| guests::Kept::of(t, e, c.email(), as_read)).unwrap_or_default();
    let (mut updates, mut names) = changes_keeping(e, c.email(), teams_meeting_taken_off, there.as_ref(), &listed);
    if names.is_empty() {
        // Nothing differs: nothing to send, unless the guests are to be told of it all the same.
        if !notify {
            let (new, key) = theirs.as_ref().map_or_else(Default::default, new_id);
            return Ok(Saved {
                href: if new.is_empty() { id.to_string() } else { new },
                etag: if key.is_empty() { change_key.to_string() } else { key },
                untold: None,
                guests_kept: false,
            });
        }
        (updates, names) = changes_keeping(e, c.email(), teams_meeting_taken_off, None, &listed);
    }
    let call = |resolution: &str, key: &str, send: &str| {
        call_sending(
            c,
            &format!(
                "<m:UpdateItem ConflictResolution=\"{resolution}\" SendMeetingInvitationsOrCancellations=\"{send}\"><m:ItemChanges>\
                 <t:ItemChange><t:ItemId Id=\"{}\"{key}/><t:Updates>{updates}</t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>",
                esc(id)
            ),
            send != "SendToNone",
        )
    };
    let send = if notify { "SendToAllAndSaveCopy" } else { "SendToNone" };
    let mut r = if notify && !change_key.is_empty() {
        call("AutoResolve", &format!(" ChangeKey=\"{}\"", esc(change_key)), send)
    } else {
        call("AlwaysOverwrite", "", send)
    };
    // The item changed on the server since it was last read and the two can't be reconciled:
    // this change goes in over it, as it always did (a change kept here forever helps no one).
    if let Err(NetError::No(why) | NetError::Protocol(why)) = &r
        && (why.contains("Conflict") || why.contains("ChangeKey"))
    {
        log::info!("{}: {why}; written over", e.summary);
        r = call("AlwaysOverwrite", "", send);
    }
    // Refused for its recipients: saved telling no one, over whatever is there (as above).
    let (m, untold) = or_untold(&e.summary, r, || call("AlwaysOverwrite", "", "SendToNone")).inspect_err(|x| {
        // What kind of item, and what was sent: the notice says the appointment's title alone.
        let kind = theirs.as_ref().and_then(|t| t.text_of("CalendarItemType")).map_or("unknown", str::trim);
        log::warn!("an appointment's change not sent (a {kind} item; sent {}): {x}", names.join(", "));
    })?;
    let (new, key) = new_id(&m);
    // Said only when a list of guests was written.
    let guests_kept =
        listed.stayed && names.iter().any(|n| matches!(*n, "calendar:RequiredAttendees" | "calendar:OptionalAttendees" | "calendar:Resources"));
    Ok(Saved { href: if new.is_empty() { id.to_string() } else { new }, etag: key, untold, guests_kept })
}

/// The appointment `id` as the server has it now (its fields as a sync reads them); `None` when
/// it won't give it.
fn server_copy(c: &Client, id: &str) -> Option<El> {
    get_items(c, &[id.to_string()], Shape::Appointment)
        .inspect_err(|x| log::info!("an appointment's copy on the server not read before changing it: {x}"))
        .ok()?
        .into_iter()
        .find(|it| it.name == "CalendarItem")
}

/// What the user's copy of someone else's meeting keeps as its organizer made it, neither set nor
/// taken off here: the meeting's pattern and the zone it's set in, and the id of a Teams meeting of
/// Quatrelle's own.
const KEPT_ON_A_GUESTS_COPY: [&str; 4] = ["calendar:Recurrence", "calendar:StartTimeZone", "calendar:EndTimeZone", events::TEAMS_MEETING_ID];

/// The changes [`update_item`] makes, field by field: each field of the appointment set, and
/// those it no longer has taken off. `me`: this account's address. `teams_meeting_taken_off`: the
/// change takes the Teams meeting out of an appointment that had one, the one time its property
/// is taken off (an appointment that never had it is sent no deletion of it).
///
/// The user's copy of someone else's meeting (the server keeps the user's answer to it, where
/// it says "Organizer" of the user's own) keeps [`KEPT_ON_A_GUESTS_COPY`]: Exchange refuses the
/// zone written on a guest's copy, and the whole change with it ("Set action is invalid for
/// property.", naming `calendar:StartTimeZone`). Two outside meetings changed here were refused
/// so at every sync on 04/11, which was taken at first for a refused answer.
#[cfg(test)]
pub(super) fn updates(e: &CalEvent, me: &str, teams_meeting_taken_off: bool) -> String {
    changes(e, me, teams_meeting_taken_off, None).0
}

/// [`updates`] with the fields' names, and only those that differ from `theirs`, the server's
/// copy when it was read (issue #312): a field it has as it is here isn't set, the rule is taken
/// off only a copy that has one, as the rooms and optional guests are. `None`: all of them.
#[cfg(test)]
pub(super) fn changes(e: &CalEvent, me: &str, teams_meeting_taken_off: bool, theirs: Option<&CalEvent>) -> (String, Vec<&'static str>) {
    changes_keeping(e, me, teams_meeting_taken_off, theirs, &guests::Kept::default())
}

/// The changes [`update_item`] makes, field by field, and their names: only those that differ
/// from `theirs`, the server's copy when it was read (`None`: all of them), as [`changes`] says. A
/// list of guests written keeps those of the server's that `listed` keeps ([`guests`]).
fn changes_keeping(
    e: &CalEvent,
    me: &str,
    teams_meeting_taken_off: bool,
    theirs: Option<&CalEvent>,
    listed: &guests::Kept,
) -> (String, Vec<&'static str>) {
    let guests_copy = !e.my_answer.is_empty();
    let kept = |uri: &str| guests_copy && KEPT_ON_A_GUESTS_COPY.contains(&uri);
    let now = theirs.map(|t| event_fields(t, me));
    let mut names = Vec::new();
    let mut updates = String::new();
    for (uri, x) in event_fields(e, me) {
        if kept(uri) || now.as_ref().is_some_and(|now| now.iter().any(|(n, y)| *n == uri && *y == x)) {
            continue;
        }
        let x = listed.with_kept(uri, x);
        updates.push_str(&format!("<t:SetItemField>{}<t:CalendarItem>{x}</t:CalendarItem></t:SetItemField>", tasks::path(uri)));
        names.push(uri);
    }
    // Taken off: the Teams meeting's id, from an appointment whose meeting was taken out; the
    // Talk meeting's link, from one that no longer has it where the server's copy does (left
    // there, it would come back with the next sync and be followed again); the pattern of an
    // appointment that no longer repeats (an occurrence never had one), where the server's copy
    // has one.
    let off = [
        (events::TEAMS_MEETING_ID, teams_meeting_taken_off),
        (events::TALK_LINK, e.talk_link.is_none() && theirs.is_some_and(|t| t.talk_link.is_some())),
        ("calendar:Recurrence", e.rrule.is_none() && e.recurrence_id.is_none() && theirs.is_none_or(|t| t.rrule.is_some())),
    ];
    for (uri, _) in off.into_iter().filter(|(uri, off)| *off && !kept(uri)) {
        updates.push_str(&format!("<t:DeleteItemField>{}</t:DeleteItemField>", tasks::path(uri)));
        names.push(uri);
    }
    // A meeting of the user's whose room was taken off loses its resources too (a plain
    // appointment, with no one invited, is left alone: nothing to take off).
    let mine = e.organizer.as_ref().is_none_or(|o| o.email.eq_ignore_ascii_case(me));
    if mine
        && !e.attendees.is_empty()
        && !e.attendees.iter().any(|a| a.is_resource())
        && theirs.is_none_or(|t| t.attendees.iter().any(|a| a.is_resource()))
    {
        updates.push_str(&match listed.of_field("calendar:Resources") {
            "" => "<t:DeleteItemField><t:FieldURI FieldURI=\"calendar:Resources\"/></t:DeleteItemField>".to_string(),
            more => format!("<t:SetItemField><t:FieldURI FieldURI=\"calendar:Resources\"/><t:CalendarItem><t:Resources>{more}</t:Resources></t:CalendarItem></t:SetItemField>"),
        });
        names.push("calendar:Resources");
    }
    // So with its optional guests, all taken off (or all made required).
    if mine
        && !e.attendees.is_empty()
        && !e.attendees.iter().any(|a| a.is_optional())
        && theirs.is_none_or(|t| t.attendees.iter().any(|a| a.is_optional()))
    {
        updates.push_str(&match listed.of_field("calendar:OptionalAttendees") {
            "" => "<t:DeleteItemField><t:FieldURI FieldURI=\"calendar:OptionalAttendees\"/></t:DeleteItemField>".to_string(),
            more => format!("<t:SetItemField><t:FieldURI FieldURI=\"calendar:OptionalAttendees\"/><t:CalendarItem><t:OptionalAttendees>{more}</t:OptionalAttendees></t:CalendarItem></t:SetItemField>"),
        });
        names.push("calendar:OptionalAttendees");
    }
    (updates, names)
}
