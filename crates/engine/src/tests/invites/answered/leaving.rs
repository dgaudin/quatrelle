// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a meeting that leaves the calendar (declined there, or removed once its
//! organizer called it off) takes its mail out of the Inbox with it.

use super::*;

/// The items of Ana's meeting in the calendar, and those asked of the server to go.
fn kept_and_going(s: &Session) -> (usize, Vec<(String, bool)>) {
    let p = &s.pim["sample"];
    let kept = p.events.iter().filter(|e| e.event.uid == meeting("", 0).uid).count();
    (kept, p.deleted.iter().map(|t| (t.href.clone(), t.quiet)).collect())
}

fn cancelled(sequence: u32) -> CalEvent {
    CalEvent { status: "CANCELLED".into(), ..meeting("Mix review", sequence) }
}

/// Declined from the calendar, the meeting leaves it, here and on the server, as when it's
/// declined in its message: it stayed, declined. Its invitations go too, and Ana is told.
#[test]
fn declined_in_the_calendar_it_leaves_it() {
    let (mut s, m) = answered_from_the_calendar("leaving-declined");
    let r = s.run("event.respond", &json!({"uid": m.uid, "answer": "declined"})).unwrap();
    assert_eq!((r["answer"].as_str(), r["moved"].as_u64()), (Some("DECLINED"), Some(2)), "{r}");
    assert_eq!(kept_and_going(&s), (0, vec![(format!("{WORK}review.ics"), false)]));
    assert!(!listed(&s, 1) && !listed(&s, 3) && listed(&s, 2), "its invitations go, another meeting's stays");
    let st = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    assert!(st.messages.iter().any(|m| m.to.iter().any(|a| a.email == ANA.1)), "Ana is told");
    done(s);
}

/// Accepted or answered maybe, it stays; the user's own meeting stays whatever is answered.
#[test]
fn only_someone_elses_declined_meeting_leaves() {
    for answer in ["accepted", "tentative"] {
        let (mut s, m) = answered_from_the_calendar(&format!("leaving-{answer}"));
        s.run("event.respond", &json!({"uid": m.uid, "answer": answer})).unwrap();
        assert_eq!(kept_and_going(&s), (1, Vec::new()), "{answer}");
        done(s);
    }
    let mut s = sample_session("leaving-own");
    let riley = Some(Attendee { email: "riley@studio.example".into(), name: "Riley".into(), ..Default::default() });
    in_calendar(&mut s, WORK, &format!("{WORK}review.ics"), CalEvent { organizer: riley, ..meeting("Mix review", 2) });
    s.run("event.respond", &json!({"uid": meeting("", 0).uid, "answer": "declined"})).unwrap();
    assert_eq!(kept_and_going(&s), (1, Vec::new()));
    done(s);
}

/// Declined with a new time, from the calendar or from the message: the proposal alone tells Ana,
/// so a server that schedules is asked not to decline for the user as the item goes.
#[test]
fn declined_with_a_new_time_the_server_tells_nothing() {
    for from_the_message in [false, true] {
        let (mut s, m) = answered_from_the_calendar(&format!("leaving-proposed-{from_the_message}"));
        let mut asked = json!({"start": m.start + 7200, "answer": "declined"});
        if from_the_message {
            let k = key(&s, "INBOX", 3);
            s.run("list.open", &json!({"key": k.to_id()})).unwrap();
        } else {
            asked["uid"] = json!(m.uid);
        }
        s.run("invite.propose", &asked).unwrap();
        assert_eq!(kept_and_going(&s), (0, vec![(format!("{WORK}review.ics"), true)]), "{from_the_message}");
        assert!(!listed(&s, 1) && !listed(&s, 3) && listed(&s, 2), "{from_the_message}");
        done(s);
    }
}

/// Removed from the calendar once called off: its cancellation and its invitations go to Deleted
/// Items, as when it's removed from the cancellation; they stayed in the Inbox. The calendar's
/// copy keeps the version it had before the cancellation. The meeting sent again later stays.
#[test]
fn removed_from_the_calendar_it_takes_its_cancellation() {
    for tidy in [true, false] {
        let mut s = sample_session(&format!("leaving-removed-{tidy}"));
        s.run("view.tidyAnsweredInvites", &json!({"on": tidy})).unwrap();
        in_calendar(&mut s, WORK, &format!("{WORK}review.ics"), cancelled(1));
        put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
        put(&mut s, "INBOX", 2, ANA, "Cancelled: Mix review", "CANCEL", &[cancelled(2)], NOW);
        put(&mut s, "INBOX", 3, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 3)], NOW);
        let other = CalEvent { uid: "lunch@soundlab.example".into(), ..cancelled(2) };
        put(&mut s, "INBOX", 4, ANA, "Cancelled: Mix review", "CANCEL", &[other], NOW);
        s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
        let r = s.run("event.removeCancelled", &json!({"uid": meeting("", 0).uid})).unwrap();
        assert_eq!(r["moved"], if tidy { 2 } else { 0 }, "{r}");
        assert_eq!(kept_and_going(&s), (0, vec![(format!("{WORK}review.ics"), true)]), "no one is told");
        assert_eq!((listed(&s, 1), listed(&s, 2)), (!tidy, !tidy));
        assert!(listed(&s, 3) && listed(&s, 4), "the later invitation and another meeting's cancellation stay");
        done(s);
    }
}

/// One occurrence called off, removed: only the mail about it goes.
#[test]
fn an_occurrence_removed_takes_only_its_own_cancellation() {
    let mut s = sample_session("leaving-occurrence");
    let second = NOW + 2 * 86_400;
    let mut series = meeting("Mix review", 1);
    series.rrule = quatrelle_model::ical::parse(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261014T100000Z\r\nRRULE:FREQ=DAILY;COUNT=5\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        0,
    )
    .events[0]
        .rrule
        .clone();
    let one = |at: i64, sequence: u32| CalEvent { recurrence_id: Some(at), start: at, end: at + 3600, ..cancelled(sequence) };
    in_calendar(&mut s, WORK, &format!("{WORK}review.ics"), series.clone());
    let mut off = s.pim["sample"].events.iter().find(|e| e.event.uid == meeting("", 0).uid).unwrap().clone();
    off.event = one(second, 1);
    s.pim_mut("sample").events.push(off);
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[series], NOW);
    put(&mut s, "INBOX", 2, ANA, "Cancelled: Mix review", "CANCEL", &[one(second, 2)], NOW);
    put(&mut s, "INBOX", 3, ANA, "Cancelled: Mix review", "CANCEL", &[one(second + 86_400, 2)], NOW);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let r = s.run("event.removeCancelled", &json!({"uid": meeting("", 0).uid, "occurrence": second})).unwrap();
    assert_eq!((r["occurrence"].as_i64(), r["moved"].as_u64()), (Some(second), Some(1)), "{r}");
    assert!(listed(&s, 1) && !listed(&s, 2) && listed(&s, 3), "the series' invitation and the other day's cancellation stay");
    done(s);
}

/// The cancellation of a meeting that isn't in the calendar any more (never answered, it went as
/// the cancellation came): its card still puts it away, with the meeting's invitations. Not from
/// Deleted Items, nor with the switch off. One someone else wrote takes nothing with it: no copy
/// here says who the organizer is.
#[test]
fn a_cancellation_whose_meeting_is_gone_can_still_be_put_away() {
    let mut s = sample_session("leaving-gone");
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    deliver(&mut s, 2, ANA, "CANCEL", &[cancelled(2)], NOW);
    let card = s.invite().unwrap();
    assert!(!card.in_calendar && card.problem.is_none());
    let k = key(&s, "INBOX", 2);
    assert!(s.cancellation_goes(&k));
    s.prefs.tidy_answered_invites = false;
    assert!(!s.cancellation_goes(&k));
    s.prefs.tidy_answered_invites = true;
    let r = s.run("invite.apply", &json!({})).unwrap();
    assert_eq!((r["removed"].as_bool(), r["moved"].as_u64()), (Some(false), Some(2)), "{r}");
    assert!(!listed(&s, 1) && !listed(&s, 2));
    let t = trash(&s);
    let in_trash = s.folder_state("sample", &t).messages.iter().find(|m| m.message_id.contains("i2@x")).map(|m| m.key.clone()).unwrap();
    assert!(!s.cancellation_goes(&in_trash), "it's there already");
    done(s);

    let mut s = sample_session("leaving-forged");
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    deliver(&mut s, 2, ZOE, "CANCEL", &[cancelled(2)], NOW);
    let r = s.run("invite.apply", &json!({})).unwrap();
    assert_eq!((r["removed"].as_bool(), r["moved"].as_u64()), (Some(false), Some(1)), "{r}");
    assert!(listed(&s, 1) && !listed(&s, 2), "Ana's invitation stays");
    done(s);
}

/// Invited to one occurrence without its series, and answering it from the calendar: its
/// organizer is told of that one, once; it was said not to be there. Invited to two of them, which
/// one is meant isn't known: nothing changes.
#[test]
fn an_occurrence_received_alone_is_answered_from_the_calendar() {
    use super::super::arrival::imap_session;
    use super::super::forwarding::{keep, mailed};
    for (answer, stat, stays) in [("accepted", "ACCEPTED", 1), ("declined", "DECLINED", 0)] {
        let (mut s, id) = imap_session(&format!("leaving-alone-{answer}"), false);
        let at = NOW + 2 * 86_400;
        let one = CalEvent { recurrence_id: Some(at), start: at, end: at + 3600, ..meeting("Mix review", 1) };
        keep(&mut s, &id, "https://dav.example.org/cal/riley/one.ics", one.clone());
        s.take_jobs();
        s.run("event.respond", &json!({"account": id, "uid": one.uid, "answer": answer})).unwrap();
        let sent = mailed(&s.take_jobs());
        assert_eq!(sent.len(), 1, "{answer}");
        let [told] = sent[0].calendar.events.as_slice() else { panic!("one part: {}", sent[0].ics) };
        assert_eq!((sent[0].calendar.method.as_deref(), told.recurrence_id), (Some("REPLY"), Some(at)), "{answer}");
        assert!(told.attendees.iter().any(|a| a.partstat == stat) && sent[0].recipients == [ANA.1.to_string()], "{answer}");
        assert_eq!(s.pim[&id].events.iter().filter(|e| e.event.uid == one.uid).count(), stays, "{answer}");
        s.pim_mut(&id).events.clear();
        for days in [3, 4] {
            let at = NOW + days * 86_400;
            keep(
                &mut s,
                &id,
                &format!("https://dav.example.org/cal/riley/{days}.ics"),
                CalEvent { recurrence_id: Some(at), start: at, ..one.clone() },
            );
        }
        let before = s.pim[&id].events.clone();
        assert!(s.run("event.respond", &json!({"account": id, "uid": one.uid, "answer": answer})).is_err());
        assert!(mailed(&s.take_jobs()).is_empty() && s.pim[&id].events == before);
        done(s);
    }
}

/// One occurrence received alone, answered from the calendar: the invitation to it goes to Deleted
/// Items; one to another occurrence of the same meeting, not in the calendar, stays to be answered.
#[test]
fn an_occurrence_answered_leaves_the_invitation_to_another() {
    let mut s = sample_session("leaving-other-occurrence");
    let one = |days: i64| {
        let at = NOW + days * 86_400;
        CalEvent { recurrence_id: Some(at), start: at, end: at + 3600, ..meeting("Mix review", 1) }
    };
    in_calendar(&mut s, WORK, &format!("{WORK}review.ics"), one(2));
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[one(2)], NOW);
    put(&mut s, "INBOX", 2, ANA, "Mix review", "REQUEST", &[one(3)], NOW);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let r = s.run("event.respond", &json!({"uid": one(2).uid, "answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 1, "{r}");
    assert!(!listed(&s, 1) && listed(&s, 2));
    done(s);
}
