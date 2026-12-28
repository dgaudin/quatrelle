// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The user's answer to a meeting in their own calendar on Exchange Online, given as Outlook
//! gives it there: Graph's `accept`, `tentativelyAccept` or `decline` on the server's copy (the
//! series', or one occurrence's instance). The server then mails the organizer and keeps the
//! answer on its copy, where Outlook on the web, phones and the organizer's tracking see it, and
//! takes a declined one out of the calendar. Mailed by Quatrelle alone, that copy stayed
//! unanswered, and a later read could take the answer here back. A new time proposed with the
//! answer goes with it there too (`proposedNewTime`), and so do the user's words (`comment`); an
//! answer the organizer isn't to be told of is kept there unsent (`sendResponse` false).

use quatrelle_model::pim::notices::warnings::{self, Said};
use quatrelle_model::pim::{AnswerReply, Proposed, owned, same_meeting};

use super::*;

/// Give the answer waiting in `e` ([`StoredEvent::respond`]): on the meeting's copy, or on the
/// occurrence's instance (the series' instance that the series started at the day meant). One
/// not in the calendar here yet, or whose series isn't stored there yet, waits for the next sync
/// ([`pending`]). `calendars`: those just listed. What came of it is noted in `out`.
pub(super) fn give(c: &Client, pim: &Pim, calendars: &[CalendarInfo], out: &mut DavSync, e: &StoredEvent) {
    let Some(answer) = e.respond.as_deref() else { return };
    // Someone else's, listed among the account's own: their copy, theirs to answer.
    if !e.href.is_empty() && !owned(calendars, &e.calendar) {
        return note(out, e, answer, Err(NetError::No(warnings::NOT_YOUR_CALENDAR.into())));
    }
    let r = match e.event.recurrence_id {
        None if e.href.is_empty() => return,
        None => answer_with(c, out, e, &e.calendar, &e.href, answer),
        Some(at) => {
            let series = pim.events.iter().find(|m| m.event.uid == e.event.uid && m.event.recurrence_id.is_none() && !m.href.is_empty());
            let id = if !e.href.is_empty() && series.is_none_or(|m| m.href != e.href) {
                Ok(Some(e.href.clone()))
            } else if let Some(series) = series {
                occurrences::instance(c, &series.calendar, &series.href, at, "").map(|i| i.map(|i| s(&i, "id")))
            } else {
                return;
            };
            let calendar = series.map_or(e.calendar.as_str(), |m| m.calendar.as_str());
            match id {
                Ok(Some(id)) => answer_with(c, out, e, calendar, &id, answer),
                Ok(None) => Err(NetError::No(warnings::NO_SUCH_OCCURRENCE.into())),
                Err(x) => Err(x),
            }
        }
    };
    note(out, e, answer, r);
}

/// Answers to meetings that weren't in the calendar here yet: found in the calendar just read (by
/// the invitation's UID) and given there. Not found yet: tried again at the next sync.
pub(super) fn pending(c: &Client, pim: &Pim, out: &mut DavSync) {
    for e in pim.events.iter().filter(|e| e.dirty && e.href.is_empty() && e.event.recurrence_id.is_none()) {
        let Some(answer) = e.respond.as_deref() else { continue };
        let found = out
            .events
            .iter()
            .find(|x| {
                x.event.recurrence_id.is_none()
                    && owned(out.calendars.as_deref().unwrap_or_default(), &x.calendar)
                    && same_meeting(&x.event.uid, &e.event.uid)
            })
            .map(|x| (x.calendar.clone(), x.href.clone()));
        if let Some((calendar, href)) = found {
            let r = answer_with(c, out, e, &calendar, &href, answer);
            note(out, e, answer, r);
        }
    }
}

/// Give `e`'s answer on the meeting `id` in `calendar`, with the new time proposed when there's
/// one ([`StoredEvent::proposed`]). An organizer who takes no proposals there (their copy says
/// so, or Graph refuses the time, HTTP 400): nothing is sent, as a decline without the time
/// would say something else than the user chose; the answer is refused, and the user is told,
/// once (`out.errors`, which the engine says once a session).
fn answer_with(c: &Client, out: &mut DavSync, e: &StoredEvent, calendar: &str, id: &str, answer: &str) -> Result<()> {
    match respond(c, calendar, id, answer, e.proposed, &e.reply) {
        Err(NetError::No(why)) if e.proposed.is_some() && (why.starts_with("HTTP 400") || why == warnings::NO_NEW_TIMES) => {
            log::info!("{}: the new time proposed was refused ({why}); nothing was sent", e.event.summary);
            out.warn(Said::NoNewTimes, &e.event.summary, "", "");
            Err(NetError::No(why))
        }
        // It may have gone (a proposal, the user's words, an answer sent again): counted as
        // given, never sent again (the organizer would get it twice), and said.
        Err(NetError::Unconfirmed(why)) => {
            log::warn!("{}: the server didn't say whether it took the answer ({why}); not sent again", e.event.summary);
            out.warn(Said::AnswerUnsure, &e.event.summary, "", "");
            Ok(())
        }
        r => r,
    }
}

/// What came of giving an answer, in `out`: given; the meeting gone from the server; refused (the
/// engine sends it again at the next sync, and refused again, says so once and lets it go); or
/// not now, tried again at the next sync.
fn note(out: &mut DavSync, e: &StoredEvent, answer: &str, r: Result<()>) {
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
        Err(NetError::Gone(why)) if !e.href.is_empty() && e.event.recurrence_id.is_none() => {
            log::info!("{}: deleted on the server ({why}); the answer given here is dropped", e.event.summary);
            if !out.gone_events.contains(&e.href) {
                out.gone_events.push(e.href.clone());
            }
        }
        Err(NetError::No(why) | NetError::Gone(why)) => {
            log::warn!("{}: the server refused the answer: {why}", e.event.summary);
            out.refused_answers.push((e.event.uid.clone(), why));
        }
        Err(x) => out.warn(Said::Failed, &e.event.summary, "", &x.to_string()),
    }
}

/// Answer (`ACCEPTED`, `TENTATIVE`, `DECLINED`) the meeting `id` in `calendar`, when its copy has
/// another (its `responseStatus`): the server tells the organizer, unless they asked for no
/// answers (`responseRequested`), as Outlook does, and takes a declined meeting out of the
/// calendar. The user's own meeting, or one in a calendar that isn't theirs, can't be answered.
/// With a new time `proposed` (a tentative answer or a decline), or the user's words
/// ([`AnswerReply::note`]), the answer always goes, sent; one to be kept quiet never is.
fn respond(c: &Client, calendar: &str, id: &str, answer: &str, proposed: Option<Proposed>, reply: &AnswerReply) -> Result<()> {
    let (action, said) = match answer {
        "ACCEPTED" => ("accept", "accepted"),
        "TENTATIVE" => ("tentativelyAccept", "tentativelyAccepted"),
        "DECLINED" => ("decline", "declined"),
        other => return Err(NetError::No(format!("no answer `{other}`"))),
    };
    if quatrelle_model::pim::shared_calendar_owner(calendar).is_some() {
        return Err(NetError::No(warnings::NOT_YOUR_CALENDAR.into()));
    }
    let path = format!("{}/events/{}", owner_path(calendar), seg(id));
    let theirs = c.get_item(&format!("{path}?$select=responseStatus,isOrganizer,responseRequested,allowNewTimeProposals"))?;
    let now = theirs.get("responseStatus").map(|r| s(r, "response")).unwrap_or_default();
    if theirs.get("isOrganizer").and_then(Value::as_bool) == Some(true) || now == "organizer" {
        return Err(NetError::No(warnings::YOUR_OWN_MEETING.into()));
    }
    // Graph takes a new time with a tentative answer or a decline, sent; not from an organizer
    // who takes none (then nothing goes: see `answer_with`).
    let proposed = proposed.filter(|_| action != "accept");
    if proposed.is_some() && theirs.get("allowNewTimeProposals").and_then(Value::as_bool) == Some(false) {
        return Err(NetError::No(warnings::NO_NEW_TIMES.into()));
    }
    let noted = proposed.is_none() && !reply.quiet && !reply.note.is_empty();
    let send = !reply.quiet && (noted || theirs.get("responseRequested").and_then(Value::as_bool) != Some(false));
    // There already: nothing to do, unless the organizer is to hear of it all the same.
    let once = proposed.is_some() || noted || (reply.again && send && now == said);
    if now == said && !once {
        return Ok(());
    }
    let body = match proposed {
        Some(p) => json!({"sendResponse": true, "proposedNewTime": {"start": date_time(p.start), "end": date_time(p.end)}}),
        None if noted => json!({"sendResponse": true, "comment": reply.note}),
        None => json!({ "sendResponse": send }),
    };
    let body = serde_json::to_vec(&body).map_err(|x| NetError::Protocol(x.to_string()))?;
    if !once {
        return c.post_item(&format!("{path}/{action}"), body).map(drop);
    }
    // With a new time or words, or again, sent once: it mails the organizer, and no read tells it
    // was taken when the answer was the same before. The answer lost, the copy read again: it has the answer now,
    // it went.
    match c.post_item_once(&format!("{path}/{action}"), body) {
        Err(NetError::Unconfirmed(why)) => {
            let now = c.get_item(&format!("{path}?$select=responseStatus")).ok().and_then(|v| v.get("responseStatus").map(|r| s(r, "response")));
            if now.is_some_and(|n| n == said) && theirs.get("responseStatus").map(|r| s(r, "response")).is_none_or(|was| was != said) {
                Ok(())
            } else {
                Err(NetError::Unconfirmed(why))
            }
        }
        r => r.map(drop),
    }
}

/// The user's own answer to the meeting `v` (Graph's `responseStatus`): `ACCEPTED`, `TENTATIVE`,
/// `DECLINED`, `NEEDS-ACTION`, or none (their own meeting, or no meeting).
pub(super) fn my_answer(v: &Value) -> String {
    match v.get("responseStatus").map(|r| s(r, "response")).as_deref() {
        Some("accepted") => "ACCEPTED",
        Some("tentativelyAccepted") => "TENTATIVE",
        Some("declined") => "DECLINED",
        Some("notResponded") => "NEEDS-ACTION",
        _ => "",
    }
    .to_string()
}

/// Whether message `id` came to its mailbox's owner as someone's delegate (`isDelegated`, a field
/// of Graph's `eventMessage` alone, so named by its type). Graph doesn't say whose. The mailbox
/// is the account's own, or `owner`'s opened in it.
pub(crate) fn received_as_delegate(c: &Client, id: &str, owner: Option<&str>) -> Result<bool> {
    let mailbox = owner.map_or_else(|| "/me".to_string(), |o| format!("/users/{}", seg(o)));
    let v = c.get_item(&format!("{mailbox}/messages/{}?$select=id,microsoft.graph.eventMessage/isDelegated", seg(id)))?;
    Ok(v.get("isDelegated").and_then(Value::as_bool).unwrap_or(false))
}
