// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a guest's proposal of a new time for the user's meeting (iTIP's `COUNTER`) on
//! its card, and Accept proposal: the meeting moves (the occurrence it names alone), its guests
//! kept here hear of it and are asked to answer again, its message leaves the Inbox. One from
//! someone not invited, from another sender than the guest it names, from a sender in doubt, for
//! an earlier version, for an occurrence cancelled, for someone else's meeting, or to an account
//! that can't send, changes nothing and sends nothing; the organizer's refusal of the user's own
//! (`DECLINECOUNTER`) is shown, nothing more (adapted from upstream 99f5be2f, c7d2c8b5, 662a46ba).
//! The servers' halves are in `net` (`fake_ews/tests/answers.rs`, `fake_graph/tests/answers.rs`).

use quatrelle_model::ical;

use super::arrival::{RILEY, arrive, imap_session};
use super::forwarding::{UID, mailed, mix_review, nothing_went, on_exchange, with_meeting};
use super::*;
use crate::Invite;

const ZOE: (&str, &str) = ("Zoe Park", "zoe@studio.example");
const SAM: (&str, &str) = ("Sam", "sam@studio.example");
const MALLORY: (&str, &str) = ("Mallory", "mallory@elsewhere.example");
/// What a receiving server writes when the sender's domain doesn't vouch for the message.
const DMARC_FAILED: &str = "Authentication-Results: mx.studio.example; dmarc=fail header.from=studio.example\r\n";
/// Two hours after the user's meeting starts (tomorrow, an hour long).
const LATER: i64 = NOW + 86_400 + 7200;
const ACCEPTED: &str = "Proposal accepted: the meeting is at {when} now.";

/// The user's meeting in account `id` a day out, an hour long, Zoe and Ana its guests (`weekly`:
/// every week, eight times), Ana's acceptance recorded; the meeting as kept. The invitations sent
/// are let go.
fn meeting(s: &mut Session, id: &str, weekly: bool) -> CalEvent {
    let mut p = json!({"account": id, "summary": "Mix", "start": NOW + 86_400, "end": NOW + 90_000,
        "attendees": "Zoe Park <zoe@studio.example>, Ana Exemple <ana@soundlab.example>"});
    if weekly {
        p["repeat"] = json!("FREQ=WEEKLY;COUNT=8");
    }
    let uid = s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    s.take_jobs();
    for e in s.pim_mut(id).events.iter_mut().filter(|e| e.event.uid == uid) {
        e.event.attendees.iter_mut().filter(|a| a.email == ANA.1).for_each(|a| a.partstat = "ACCEPTED".into());
    }
    let own = master(s, id, &uid);
    assert_eq!(own.organizer.as_ref().map(|o| o.email.as_str()), Some(RILEY), "the user organizes it");
    own
}

/// The series of the meeting `uid` as kept in account `id`.
fn master(s: &Session, id: &str, uid: &str) -> CalEvent {
    s.pim[id].events.iter().find(|e| e.event.uid == uid && e.event.recurrence_id.is_none()).unwrap().event.clone()
}

/// `from`'s proposal of `start` to `end` for `own`, as their program writes it: them alone among
/// its guests, tentatively.
fn proposal(own: &CalEvent, from: (&str, &str), start: i64, end: i64) -> CalEvent {
    CalEvent {
        organizer: Some(Attendee { email: RILEY.into(), name: "Riley".into(), ..Default::default() }),
        attendees: vec![Attendee { email: from.1.into(), name: from.0.into(), partstat: "TENTATIVE".into(), ..Default::default() }],
        start,
        end,
        rrule: None,
        ..own.clone()
    }
}

/// `proposal`, for the occurrence starting at `at` alone.
fn for_occurrence(own: &CalEvent, from: (&str, &str), at: i64, start: i64, end: i64) -> CalEvent {
    CalEvent { recurrence_id: Some(at), ..proposal(own, from, start, end) }
}

/// A message from `from` carrying `events` with `method`, with `head` (whole header lines) before
/// its own header.
fn mail(n: u32, from: (&str, &str), method: &str, events: &[CalEvent], head: &str) -> Vec<u8> {
    let ics = ical::write(events, Some(method), NOW);
    let d = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Riley", RILEY)],
        subject: format!("New time proposed: Mix {n}"),
        body: "See the calendar.".into(),
        attachments: vec![quatrelle_mime::OutAttachment {
            name: "invite.ics".into(),
            mime: format!("text/calendar; method={method}"),
            data: ics.into_bytes(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&d, &EmailAddress::new(from.0, from.1), NOW, &format!("<p{n}@x>")).unwrap();
    [head.as_bytes(), raw.as_slice()].concat()
}

/// `from`'s proposal for `own`, come into account `id`'s Inbox and opened: its message and card.
fn comes(s: &mut Session, id: &str, n: u32, raw: Vec<u8>) -> (MessageKey, Invite) {
    let key = arrive(s, id, n, raw);
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.settle_whose();
    let inv = s.invite().expect("its card");
    (key, inv)
}

fn accept(s: &mut Session) -> Result<Value, CmdError> {
    s.run("invite.acceptProposal", &json!({}))
}

fn in_inbox(s: &mut Session, key: &MessageKey) -> bool {
    s.folder_state(&key.account, "INBOX").messages.iter().any(|m| m.key == *key)
}

/// Accept proposal on the message `key` open refused, saying `why`: the calendar as it was,
/// nothing sent nor asked of a server, the message still in the Inbox.
fn refused(s: &mut Session, key: &MessageKey, why: &str) {
    let before = s.pim[&key.account].events.clone();
    s.take_jobs();
    let e = accept(s).expect_err("refused");
    assert!(e.to_string().contains(why), "{e}");
    assert_eq!(s.pim[&key.account].events, before, "the calendar as it was");
    assert!(nothing_went(&s.take_jobs()), "nothing sent");
    assert!(in_inbox(s, key), "the message stays");
    assert!(!s.notices.iter().any(|n| n.template == ACCEPTED), "{:?}", s.notices);
}

#[test]
fn a_guests_proposal_shows_who_and_when() {
    let (mut s, id) = imap_session("proposal-card", true);
    let own = meeting(&mut s, &id, false);
    let (_, inv) = comes(&mut s, &id, 1001, mail(1, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], ""));
    assert_eq!(inv.method, "COUNTER");
    let p = inv.proposal.clone().expect("a proposal");
    assert_eq!((p.who.as_str(), p.start, p.end, p.occurrence), (ZOE.0, LATER, LATER + 1800, None));
    assert_eq!((p.account.as_str(), p.kept.as_deref(), p.meeting.as_str()), (id.as_str(), Some(own.uid.as_str()), own.summary.as_str()));
    assert_eq!(p.guests, own.attendees.iter().map(|a| if a.name.is_empty() { a.email.clone() } else { a.name.clone() }).collect::<Vec<_>>());
    assert!(inv.in_calendar && !inv.recorded && inv.problem.is_none(), "{inv:?}");
    assert_eq!(inv.replier.map(|a| a.email), Some(ZOE.1.to_string()));
    // Neither an invitation to answer nor an answer to record.
    assert!(s.run("invite.respond", &json!({"answer": "accepted"})).is_err());
    assert!(s.run("invite.apply", &json!({})).is_err());
    // One that names no end keeps the meeting's length.
    let (_, inv) = comes(&mut s, &id, 1002, mail(2, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER)], ""));
    assert_eq!(inv.proposal.map(|p| (p.start, p.end)), Some((LATER, LATER + 3600)));
    // Shown, nothing changed nor sent.
    assert_eq!(master(&s, &id, &own.uid), own);
    assert!(nothing_went(&s.take_jobs()));
    done(s);
}

#[test]
fn accepting_moves_the_meeting_and_tells_the_guests() {
    let (mut s, id) = imap_session("proposal-accept", true);
    let own = meeting(&mut s, &id, false);
    // Her proposal names someone besides her: never told.
    let mut p = proposal(&own, ZOE, LATER, LATER + 1800);
    p.attendees.push(Attendee { email: MALLORY.1.into(), name: MALLORY.0.into(), ..Default::default() });
    let (key, _) = comes(&mut s, &id, 1001, mail(1, ZOE, "COUNTER", &[p], ""));
    s.take_jobs();
    let r = accept(&mut s).unwrap();
    assert_eq!((r["start"].as_i64(), r["end"].as_i64(), r["told"].as_str()), (Some(LATER), Some(LATER + 1800), Some("mail")), "{r}");
    let moved = master(&s, &id, &own.uid);
    assert_eq!((moved.start, moved.end, moved.sequence), (LATER, LATER + 1800, own.sequence + 1));
    let guests: Vec<(&str, &str)> = moved.attendees.iter().filter(|a| a.email != RILEY).map(|a| (a.email.as_str(), a.partstat.as_str())).collect();
    assert_eq!(guests, [(ZOE.1, "NEEDS-ACTION"), (ANA.1, "NEEDS-ACTION")], "asked to answer again");
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1, "one update");
    let mut to = sent[0].recipients.clone();
    to.sort();
    assert_eq!(to, [ANA.1, ZOE.1], "the guests kept here, no one the proposal names besides");
    let update = &sent[0].calendar.events[0];
    assert_eq!(
        (sent[0].calendar.method.as_deref(), update.start, update.end, update.sequence),
        (Some("REQUEST"), LATER, LATER + 1800, own.sequence + 1)
    );
    assert!(!in_inbox(&mut s, &key), "the proposal goes to Deleted Items");
    assert!(s.notices.iter().any(|n| n.template == ACCEPTED), "{:?}", s.notices);
    // The same proposal again (for the version before the move): taken already, nothing more done.
    let (_, inv) = comes(&mut s, &id, 1002, mail(2, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], ""));
    assert!(inv.recorded && inv.in_calendar && inv.problem.is_none(), "{inv:?}");
    assert_eq!(accept(&mut s).unwrap()["taken"], true);
    assert_eq!(master(&s, &id, &own.uid).sequence, own.sequence + 1);
    assert!(nothing_went(&s.take_jobs()));
    done(s);
}

#[test]
fn accepting_a_proposal_for_one_occurrence_moves_it_alone() {
    let (mut s, id) = imap_session("proposal-occurrence", true);
    let own = meeting(&mut s, &id, true);
    let at = own.start + 2 * WEEK;
    let (_, inv) = comes(&mut s, &id, 1001, mail(1, ZOE, "COUNTER", &[for_occurrence(&own, ZOE, at, at + 7200, at + 10_800)], ""));
    assert_eq!(inv.proposal.as_ref().map(|p| (p.start, p.end, p.occurrence)), Some((at + 7200, at + 10_800, Some(at))));
    assert!(inv.in_calendar && inv.problem.is_none(), "{inv:?}");
    s.take_jobs();
    let r = accept(&mut s).unwrap();
    assert_eq!(r["occurrence"].as_i64(), Some(at), "{r}");
    let instance = s.pim[&id].events.iter().find(|e| e.event.uid == own.uid && e.event.recurrence_id == Some(at)).expect("an instance of its own");
    assert_eq!((instance.event.start, instance.event.end), (at + 7200, at + 10_800));
    let series = master(&s, &id, &own.uid);
    assert_eq!((series.start, series.end, &series.rrule), (own.start, own.end, &own.rrule), "the series stays");
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].calendar.events.iter().map(|e| e.recurrence_id).collect::<Vec<_>>(), [Some(at)], "that occurrence alone");
    done(s);
}

#[test]
fn a_proposal_for_an_older_version_is_refused() {
    let (mut s, id) = imap_session("proposal-older", true);
    let own = meeting(&mut s, &id, false);
    // A new title alone makes no new version: a proposal for the one before is still for it.
    s.run("event.update", &json!({"uid": own.uid, "summary": "Mix and master"})).unwrap();
    assert_eq!(master(&s, &id, &own.uid).sequence, own.sequence);
    let (_, inv) = comes(&mut s, &id, 1001, mail(1, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], ""));
    assert!(inv.in_calendar && inv.problem.is_none(), "{inv:?}");
    // Moved since, its guests told: the proposal is for the version before.
    s.run("event.update", &json!({"uid": own.uid, "start": NOW + 2 * 86_400, "end": NOW + 2 * 86_400 + 3600})).unwrap();
    let now = master(&s, &id, &own.uid);
    assert_eq!(now.sequence, own.sequence + 1);
    let (key, inv) = comes(&mut s, &id, 1002, mail(2, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], ""));
    assert_eq!(inv.problem, Some(InviteProblem::OutOfDate), "{inv:?}");
    refused(&mut s, &key, "the proposal is for an earlier version");
    // One for the version as it is: taken.
    comes(&mut s, &id, 1003, mail(3, ZOE, "COUNTER", &[proposal(&now, ZOE, LATER, LATER + 1800)], ""));
    accept(&mut s).unwrap();
    assert_eq!(master(&s, &id, &own.uid).start, LATER);
    done(s);
}

#[test]
fn a_proposal_from_someone_not_invited_does_nothing() {
    let (mut s, id) = imap_session("proposal-stranger", true);
    let own = meeting(&mut s, &id, false);
    let (key, inv) = comes(&mut s, &id, 1001, mail(1, MALLORY, "COUNTER", &[proposal(&own, MALLORY, LATER, LATER + 1800)], ""));
    assert_eq!(inv.problem, Some(InviteProblem::NotFromGuest), "{inv:?}");
    assert_eq!(inv.proposal.map(|p| p.who), Some(MALLORY.0.to_string()), "shown");
    refused(&mut s, &key, "the proposal's sender isn't among the meeting's guests");
    // Even for the time the meeting is at: never shown as taken.
    let (key, inv) = comes(&mut s, &id, 1002, mail(2, MALLORY, "COUNTER", &[proposal(&own, MALLORY, own.start, own.end)], ""));
    assert_eq!(inv.problem, Some(InviteProblem::NotFromGuest), "{inv:?}");
    assert!(!inv.recorded, "{inv:?}");
    refused(&mut s, &key, "the proposal's sender isn't among the meeting's guests");
    done(s);
}

#[test]
fn a_proposal_from_another_sender_than_the_guest_does_nothing() {
    let (mut s, id) = imap_session("proposal-other-sender", true);
    let own = meeting(&mut s, &id, false);
    // Mallory writes Zoe's proposal: shown as his.
    let (key, inv) = comes(&mut s, &id, 1001, mail(1, MALLORY, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], ""));
    assert_eq!(inv.problem, Some(InviteProblem::NotFromGuest), "{inv:?}");
    assert!(inv.replier.is_none(), "{inv:?}");
    assert_eq!(inv.proposal.map(|p| p.who), Some(MALLORY.1.to_string()), "the sender's address, not the guest's name");
    refused(&mut s, &key, "the proposal wasn't sent by the guest it's from");
    // Her name shows another address than the one it came from: the sender check says so.
    let shown = ("ana@soundlab.example", ZOE.1);
    let (key, inv) = comes(&mut s, &id, 1002, mail(2, shown, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], ""));
    assert_eq!(inv.problem, Some(InviteProblem::NotFromGuest), "{inv:?}");
    refused(&mut s, &key, "the proposal's sender can't be confirmed");
    // Her domain doesn't vouch for it: someone else may have written her address.
    let (key, inv) = comes(&mut s, &id, 1003, mail(3, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], DMARC_FAILED));
    assert_eq!(inv.problem, Some(InviteProblem::NotFromGuest), "{inv:?}");
    refused(&mut s, &key, "the proposal's sender can't be confirmed");
    done(s);
}

#[test]
fn a_proposal_for_a_cancelled_occurrence_is_refused() {
    let (mut s, id) = imap_session("proposal-cancelled", true);
    let own = meeting(&mut s, &id, true);
    let at = own.start + 2 * WEEK;
    s.run("event.delete", &json!({"uid": own.uid, "occurrence": at})).unwrap();
    let (key, inv) = comes(&mut s, &id, 1001, mail(1, ZOE, "COUNTER", &[for_occurrence(&own, ZOE, at, at + 7200, at + 10_800)], ""));
    assert!(!inv.in_calendar, "{inv:?}");
    refused(&mut s, &key, "the occurrence the proposal is for was cancelled");
    done(s);
}

/// An account whose mail can't go (no outgoing server): the guests couldn't hear of the move, so
/// nothing moves.
#[test]
fn a_proposal_to_an_account_that_cant_send_is_refused() {
    let (mut s, id) = imap_session("proposal-unsent", true);
    let own = meeting(&mut s, &id, false);
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.smtp.host.clear();
    }
    let (key, _) = comes(&mut s, &id, 1001, mail(1, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], ""));
    refused(&mut s, &key, "no outgoing (SMTP) server");
    done(s);
}

/// The user's meeting as Exchange or Microsoft 365 keeps it (`mix_review`'s time and UID).
fn own_on_exchange() -> CalEvent {
    let guest = |who: (&str, &str)| Attendee { email: who.1.into(), name: who.0.into(), partstat: "ACCEPTED".into(), ..Default::default() };
    CalEvent {
        organizer: Some(Attendee { email: RILEY.into(), name: "Riley".into(), ..Default::default() }),
        attendees: vec![guest(ZOE), guest(ANA)],
        ..mix_review(RILEY)
    }
}

/// On Exchange or Microsoft 365, the proposal (read from its message, as the server gives it) is
/// taken on the copy the server keeps (`kept`): moved, and marked for the next sync to have the
/// server tell the guests. Nothing is mailed from here.
fn taken_by_the_server(s: &mut Session, kept: &str) {
    let own = own_on_exchange();
    deliver(s, 1, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], NOW);
    let key = s.reading.as_ref().map(|r| r.key.clone()).unwrap();
    let inv = s.invite().expect("its card");
    assert!(inv.in_calendar && inv.problem.is_none() && inv.proposal.is_some(), "{inv:?}");
    s.take_jobs();
    let r = accept(s).unwrap();
    assert_eq!((r["told"].as_str(), r["uid"].as_str()), (Some("server"), Some(kept)), "{r}");
    let copy = &s.pim["sample"].events[0];
    assert_eq!((copy.event.uid.as_str(), copy.event.start, copy.event.end), (kept, LATER, LATER + 1800));
    assert!(copy.notify && copy.dirty, "the next sync has the server send the update");
    let jobs = s.take_jobs();
    assert!(mailed(&jobs).is_empty() && !jobs.iter().any(|j| matches!(j, Job::Send { .. })), "nothing mailed from here: {jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, Job::SyncDav { .. })), "{jobs:?}");
    assert!(!s.folder_state("sample", "INBOX").messages.iter().any(|m| m.key == key), "the proposal goes to Deleted Items");
}

#[test]
fn on_ews_the_update_goes_through_the_server() {
    let own = own_on_exchange();
    let mut s = on_exchange("proposal-ews", false, "AAMk-E1", own.clone());
    // Exchange keeps a single appointment as `UID#start`; the proposal names the meeting's UID.
    taken_by_the_server(&mut s, &format!("{UID}#{}", own.start));
    done(s);
}

#[test]
fn on_graph_too() {
    let mut s = on_exchange("proposal-graph", true, "EV-1", own_on_exchange());
    taken_by_the_server(&mut s, UID);
    done(s);
}

#[test]
fn a_declined_proposal_is_shown() {
    // Ana's meeting, the user invited, who proposed a new time; Ana turns it down.
    let (mut s, id) = with_meeting("proposal-declined");
    let theirs = mix_review(RILEY);
    let (_, inv) = comes(&mut s, &id, 1001, mail(1, ANA, "DECLINECOUNTER", std::slice::from_ref(&theirs), ""));
    assert_eq!(inv.method, "DECLINECOUNTER");
    assert!(inv.in_calendar && inv.problem.is_none() && inv.proposal.is_none() && inv.replier.is_none(), "{inv:?}");
    // Shown, nothing to do.
    let before = s.pim[&id].events.clone();
    s.take_jobs();
    assert!(accept(&mut s).is_err());
    assert!(s.run("invite.apply", &json!({})).is_err());
    assert_eq!(s.pim[&id].events, before);
    assert!(nothing_went(&s.take_jobs()));
    // From someone other than the organizer, it says so.
    let (_, inv) = comes(&mut s, &id, 1002, mail(2, MALLORY, "DECLINECOUNTER", std::slice::from_ref(&theirs), ""));
    assert_eq!(inv.problem, Some(InviteProblem::NotFromOrganizer), "{inv:?}");
    // A guest's proposal for a meeting that isn't the user's: shown, not taken.
    let mut sams = theirs.clone();
    sams.attendees.push(Attendee { email: SAM.1.into(), name: SAM.0.into(), ..Default::default() });
    let counter = CalEvent { organizer: theirs.organizer.clone(), ..proposal(&sams, SAM, LATER, LATER + 1800) };
    let (key, inv) = comes(&mut s, &id, 1003, mail(3, SAM, "COUNTER", std::slice::from_ref(&counter), ""));
    assert!(!inv.in_calendar && inv.problem.is_none(), "{inv:?}");
    refused(&mut s, &key, "the proposal isn't for a meeting you organize from this account");
    // Sent by someone else than the guest it names, it says so there too.
    let (_, inv) = comes(&mut s, &id, 1004, mail(4, MALLORY, "COUNTER", &[counter], ""));
    assert_eq!(inv.problem, Some(InviteProblem::NotFromGuest), "{inv:?}");
    done(s);
}

/// A proposal for a series that names no occurrence and doesn't say it's for all of it (no rule
/// with it: an Exchange guest's appointment of its own sends it so) can't tell which occurrence
/// it's for: nothing to take, the series stays. A series made of added days alone (`RDATE`) has
/// the occurrence a proposal names moved alone, as one with a rule.
#[test]
fn a_proposal_naming_no_occurrence_of_a_series_is_refused() {
    let (mut s, id) = imap_session("proposal-unnamed", true);
    let own = meeting(&mut s, &id, true);
    let at = own.start + 2 * WEEK;
    let (key, inv) = comes(&mut s, &id, 1001, mail(1, ZOE, "COUNTER", &[proposal(&own, ZOE, at + 7200, at + 10_800)], ""));
    assert!(!inv.in_calendar, "{inv:?}");
    refused(&mut s, &key, "doesn't say which occurrence");
    assert_eq!(master(&s, &id, &own.uid), own);
    // One for the whole series says so, its rule with it.
    let whole = CalEvent { rrule: own.rrule.clone(), ..proposal(&own, ZOE, LATER, LATER + 1800) };
    let (_, inv) = comes(&mut s, &id, 1002, mail(2, ZOE, "COUNTER", &[whole], ""));
    assert!(inv.in_calendar && inv.problem.is_none(), "{inv:?}");
    done(s);

    let (mut s, id) = imap_session("proposal-rdates", true);
    let mut own = meeting(&mut s, &id, false);
    let (second, third) = (own.start + 3 * 86_400, own.start + 10 * 86_400);
    for e in s.pim_mut(&id).events.iter_mut().filter(|e| e.event.uid == own.uid) {
        e.event.rdates = vec![second, third];
    }
    own.rdates = vec![second, third];
    let (_, inv) = comes(&mut s, &id, 1001, mail(1, ZOE, "COUNTER", &[for_occurrence(&own, ZOE, second, second + 7200, second + 10_800)], ""));
    assert_eq!(inv.proposal.as_ref().and_then(|p| p.occurrence), Some(second), "{inv:?}");
    accept(&mut s).unwrap();
    let series = master(&s, &id, &own.uid);
    assert_eq!((series.start, &series.rdates), (own.start, &own.rdates), "the series stays");
    let instance = s.pim[&id].events.iter().find(|e| e.event.uid == own.uid && e.event.recurrence_id == Some(second)).expect("its own");
    assert_eq!((instance.event.start, instance.event.end), (second + 7200, second + 10_800));
    done(s);
}

/// Undo after Accept proposal: the message comes back first, then the meeting goes back to its
/// time in the account it was moved in (another of the user's accounts, invited to it and first
/// in their order, keeps its own copy), its guests told once more, as after any move undone.
#[test]
fn undoing_an_accepted_proposal_puts_the_meeting_back_where_it_was() {
    let (mut s, id) = imap_session("proposal-undo", true);
    let own = meeting(&mut s, &id, false);
    let home =
        s.run("account.add", &json!({"email": "riley.home@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.accounts.rotate_right(1);
    let theirs = StoredEvent { calendar: quatrelle_model::pim::LOCAL.into(), event: own.clone(), ..Default::default() };
    s.pim_mut(&home).events.push(theirs.clone());
    let raw = mail(1, ZOE, "COUNTER", &[proposal(&own, ZOE, LATER, LATER + 1800)], "");
    comes(&mut s, &id, 1001, raw.clone());
    accept(&mut s).unwrap();
    assert_eq!(master(&s, &id, &own.uid).start, LATER);
    // The server has moved the message to Deleted Items.
    let store = s.store.clone().unwrap();
    let there = MessageKey { account: id.clone(), folder: "Trash".into(), validity: 7, uid: 1 };
    let mut trash = quatrelle_store::FolderState { validity: 7, uid_next: 2, ..Default::default() };
    trash.messages.push(quatrelle_mime::summary_from_full(&raw, there, quatrelle_model::Flags::default(), 0, NOW));
    store.save_folder(&id, "Trash", &trash).unwrap();
    s.forget_echoes(&id);
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Trash".into() });
    s.take_jobs();
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(master(&s, &id, &own.uid).start, LATER, "the message back first");
    s.run("edit.undo", &json!({})).unwrap();
    let back = master(&s, &id, &own.uid);
    assert_eq!((back.start, back.end), (own.start, own.end), "back where it was");
    assert_eq!(s.pim[&home].events, [theirs], "the other account's copy as it was");
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1, "one update for its return");
    assert_eq!(sent[0].account, id);
    done(s);
}
