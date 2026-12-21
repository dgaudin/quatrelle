// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a mailbox's work time in a time zone of its own. Hours that would run past
//! midnight here are kept in the mailbox's zone; each side is compared with what it was when they
//! agreed, so a change of clocks in one zone alone changes neither; one work time serves several
//! mailboxes, each as it is.

use super::*;
use quatrelle_model::zone::Zone;

/// 2026-11-16, a Monday, 00:00 UTC: winter in Paris (UTC+1), summer in Sydney (UTC+11).
const MONDAY: i64 = 1_794_787_200;
const HOUR: i64 = 3600;
const DAY: i64 = 86_400;

/// An Exchange account (or Microsoft 365 one) on a computer in Paris, on Monday 16 November at
/// noon there.
fn in_paris(name: &str) -> (Session, String) {
    let (mut s, id) = exchange(name);
    s.set_clock(MONDAY + 11 * HOUR, 3600);
    s.set_zone(Some("Europe/Paris"));
    assert_eq!(s.clock.local_zone(), Zone::named("Europe/Paris").unwrap());
    (s, id)
}

/// Sydney's zone as Exchange writes one, by its Windows name.
fn sydney() -> WorkZone {
    WorkZone::of_zone(&Zone::named("Australia/Sydney").unwrap(), 2026)
}

/// Monday to Friday, 08:00 to 17:00 in Sydney.
fn sydney_hours() -> WorkHours {
    WorkHours { periods: vec![WorkPeriod::default()], zone: sydney() }
}

/// 08:00 to 17:00 in Sydney (UTC+11 in November) is 22:00 to 07:00 in Paris: past midnight, so the
/// hours are taken as they are, with Sydney's zone, and shaded where they fall here. Nothing is
/// written, and the same again is agreed.
#[test]
pub(super) fn a_far_mailboxs_hours_keep_its_zone() {
    let (mut s, id) = in_paris("mailbox-work-sydney");
    said(&mut s, &id, Some(sydney_hours()));
    assert_eq!(s.work_time(), WorkPeriod::default(), "the hours as the mailbox has them");
    assert_eq!(s.prefs.calendar_look.work_zone, Some(sydney()));
    assert_eq!((work_jobs(&mut s), told(&s, TAKEN)), (vec![], 1), "taken, nothing written");
    assert!(!s.prefs.calendar_look.work_set);
    // Monday in Paris: Sydney's Monday till 07:00, its Tuesday from 22:00.
    let paris = |h: i64| MONDAY - HOUR + h * HOUR;
    assert_eq!(s.work_spans(paris(0), paris(24)), [(paris(0), paris(7)), (paris(22), paris(24))]);
    assert_eq!(s.work_offset_at(MONDAY), 11 * HOUR);
    assert_eq!(s.work_json()["zone"]["offset"], json!(11 * 60));
    // Read again: the same, agreed; nothing taken nor written.
    said(&mut s, &id, Some(sydney_hours()));
    assert_eq!((work_jobs(&mut s), told(&s, TAKEN)), (vec![], 1));
    // Changed here: written in the mailbox's zone, the hours as set.
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)]);
    answer(&mut s, &id, Some(sydney_hours()), false);
    let ours = WorkHours { periods: vec![WorkPeriod { start: 9 * 60, ..WorkPeriod::default() }], zone: sydney() };
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(ours), Some(sydney_hours()))]);
    assert_eq!(s.prefs.calendar_look.work_zone, Some(sydney()), "still Sydney's");
    done(s);
}

/// Hours that fit this computer's day are moved into its zone: 09:00 to 17:00 in New York (UTC−5
/// in November) is 15:00 to 23:00 in Paris, the work time in this computer's zone.
#[test]
pub(super) fn hours_that_fit_are_moved_into_this_computers_zone() {
    let (mut s, id) = in_paris("mailbox-work-new-york");
    said(&mut s, &id, Some(mailbox(MONDAY_TO_FRIDAY, 9 * 60, 17 * 60, -300)));
    assert_eq!(s.work_time(), WorkPeriod { days: MONDAY_TO_FRIDAY, start: 15 * 60, end: 23 * 60 });
    assert_eq!((s.prefs.calendar_look.work_zone.clone(), work_jobs(&mut s)), (None, vec![]));
    assert!(s.work_json().get("zone").is_none());
    let paris = |h: i64| MONDAY - HOUR + h * HOUR;
    assert_eq!(s.work_spans(paris(0), paris(24)), [(paris(15), paris(23))]);
    done(s);
}

/// `calendar.workTimeHere`: the hours as they read, now in this computer's zone; the work time
/// counts as set here, and each mailbox is read to be written over: in its own zone when the hours
/// fit its day, else in this computer's. Once in it, the command changes nothing.
#[test]
pub(super) fn put_back_in_this_computers_zone() {
    let (mut s, id) = in_paris("mailbox-work-here-again");
    said(&mut s, &id, Some(sydney_hours()));
    work_jobs(&mut s);
    let answered = s.run("calendar.workTimeHere", &json!({})).unwrap();
    assert_eq!((s.prefs.calendar_look.work_zone.clone(), s.prefs.calendar_look.work_set), (None, true));
    assert_eq!((answered["start"].clone(), answered.get("zone")), (json!("08:00"), None));
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)], "read, to be written over");
    let paris = |h: i64| MONDAY - HOUR + h * HOUR;
    assert_eq!(s.work_spans(paris(0), paris(24)), [(paris(8), paris(17))]);
    // 08:00 to 17:00 in Paris is 18:00 to 03:00 in Sydney: written in Paris's zone.
    answer(&mut s, &id, Some(sydney_hours()), false);
    let here = WorkHours { periods: vec![WorkPeriod::default()], zone: s.local_work_zone() };
    assert_eq!(here.zone.name.as_deref(), Some("Romance Standard Time"));
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(here.clone()), Some(sydney_hours()))]);
    answer(&mut s, &id, Some(here.clone()), true);
    said(&mut s, &id, Some(here));
    assert_eq!(work_jobs(&mut s), [], "agreed");
    s.run("calendar.workTimeHere", &json!({})).unwrap();
    assert_eq!(work_jobs(&mut s), [], "already here: nothing to write");
    done(s);
}

/// 08:00 to 16:00 in the Pacific is 15:00 to 23:00 here (UTC) in October, its summer, and 16:00
/// to 24:00 in November: neither side changed, so nothing is taken, said nor written.
#[test]
pub(super) fn a_change_of_clocks_in_one_zone_is_not_a_change_in_outlook() {
    let (mut s, id) = exchange("mailbox-work-clocks");
    let pacific = WorkHours {
        periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start: 8 * 60, end: 16 * 60 }],
        zone: WorkZone { bias: 480, name: Some("Pacific Standard Time".into()), ..WorkZone::default() },
    };
    said(&mut s, &id, Some(pacific.clone()));
    assert_eq!((s.work_time().start, s.work_time().end), (15 * 60, 23 * 60));
    s.notices.clear();
    s.set_clock(MONDAY + 12 * HOUR, 0);
    said(&mut s, &id, Some(pacific.clone()));
    assert_eq!((s.work_time().start, work_jobs(&mut s)), (15 * 60, vec![]));
    assert!(s.notices.is_empty(), "nothing taken: {:?}", s.notices);
    // Set here since: the clocks' change isn't Outlook's, Quatrelle's is written.
    s.run("calendar.workHours", &json!({"end": "22:00"})).unwrap();
    work_jobs(&mut s);
    answer(&mut s, &id, Some(pacific.clone()), false);
    let ours = WorkHours { periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start: 7 * 60, end: 14 * 60 }], zone: pacific.zone.clone() };
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(ours), Some(pacific))]);
    done(s);
}

/// Taken from the first mailbox met, the work time is left as it is in a second (its Outlook hours
/// were never set here, and may be another job's), and a change taken from one isn't written to
/// the other; a change made here goes to both, each in its own zone, or in this computer's where
/// the hours would run past midnight in the mailbox's.
#[test]
pub(super) fn one_work_time_serves_several_mailboxes_as_they_are() {
    let (mut s, a) = exchange("mailbox-work-several");
    said(&mut s, &a, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 16 * 60, 0)));
    let b = another(&mut s, "riley@contoso.example");
    let far = mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 660);
    said(&mut s, &b, Some(far.clone()));
    assert_eq!((work_jobs(&mut s), s.work_time().start, s.prefs.calendar_look.work_zone.clone()), (vec![], 8 * 60, None), "each its own");
    // Changed in the first one's Outlook: taken, and not written to the second.
    said(&mut s, &a, Some(mailbox(MONDAY_TO_FRIDAY, 7 * 60, 15 * 60, 0)));
    assert_eq!(s.work_time().start, 7 * 60);
    said(&mut s, &b, Some(far.clone()));
    assert_eq!(work_jobs(&mut s), []);
    // Changed here: written to both, 07:00 to 17:00 being 18:00 to 04:00 eleven hours east.
    s.run("calendar.workHours", &json!({"end": "17:00"})).unwrap();
    work_jobs(&mut s);
    let theirs = mailbox(MONDAY_TO_FRIDAY, 7 * 60, 15 * 60, 0);
    said(&mut s, &a, Some(theirs.clone()));
    said(&mut s, &b, Some(far.clone()));
    let ours = mailbox(MONDAY_TO_FRIDAY, 7 * 60, 17 * 60, 0);
    let here = WorkHours { periods: ours.periods.clone(), zone: s.local_work_zone() };
    assert_eq!(work_jobs(&mut s), [(a, Some(ours), Some(theirs)), (b, Some(here), Some(far))]);
    done(s);
}

/// A change made here that one mailbox refuses (changed in Outlook meanwhile) may already have
/// been written to another: Outlook's, the newer, is taken, and the other is read again and given
/// it, once; whichever answer comes first.
#[test]
pub(super) fn a_refused_write_is_taken_and_given_to_the_others_once() {
    for refused_first in [true, false] {
        let (mut s, a) = exchange(&format!("mailbox-work-spread-{refused_first}"));
        let b = another(&mut s, "riley@contoso.example");
        let old = mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0);
        said(&mut s, &a, Some(old.clone()));
        said(&mut s, &b, Some(old.clone()));
        // A change made here: both read, both to be written.
        s.run("calendar.workHours", &json!({"start": "10:00"})).unwrap();
        work_jobs(&mut s);
        answer(&mut s, &a, Some(old.clone()), false);
        answer(&mut s, &b, Some(old.clone()), false);
        let ours = mailbox(MONDAY_TO_FRIDAY, 10 * 60, 17 * 60, 0);
        assert_eq!(work_jobs(&mut s), [(a.clone(), Some(ours.clone()), Some(old.clone())), (b.clone(), Some(ours.clone()), Some(old.clone()))]);
        // The first refuses (changed in Outlook meanwhile); the second writes the change.
        let outlook = mailbox(MONDAY_TO_FRIDAY, 7 * 60, 15 * 60, 0);
        let latest = |s: &Session, id: &str| s.work_sync.asked.get(id).map_or(0, |w| w.0);
        let (ra, rb) = (latest(&s, &a), latest(&s, &b));
        let refuse = Event::WorkTime { account: a.clone(), request: ra, work: Some(outlook.clone()), error: None, written: false };
        let write = Event::WorkTime { account: b.clone(), request: rb, work: Some(ours.clone()), error: None, written: true };
        let events = if refused_first { [refuse, write] } else { [write, refuse] };
        for e in events {
            s.apply(e);
        }
        assert_eq!((s.work_time().start, s.work_time().end, told(&s, TAKEN)), (7 * 60, 15 * 60, 1), "{refused_first}: taken");
        // The second read again, and given the one taken over the change it holds.
        assert_eq!(work_jobs(&mut s), [(b.clone(), None, None)], "{refused_first}");
        answer(&mut s, &b, Some(ours.clone()), false);
        assert_eq!(work_jobs(&mut s), [(b.clone(), Some(outlook.clone()), Some(ours))], "{refused_first}");
        answer(&mut s, &b, Some(outlook.clone()), true);
        assert_eq!(work_jobs(&mut s), [], "{refused_first}: once");
        said(&mut s, &a, Some(outlook.clone()));
        said(&mut s, &b, Some(outlook));
        assert_eq!((work_jobs(&mut s), s.work_time().start, told(&s, TAKEN)), (vec![], 7 * 60, 1), "{refused_first}: agreed");
        done(s);
    }
}

/// A write's answer is agreed on as the work time the write gave the mailbox: kept its own way (to
/// the quarter hour, say), it isn't written again; the work time changed since (taken from another
/// mailbox while the write was on its way), the mailbox is read again and given it.
#[test]
pub(super) fn a_write_answer_is_agreed_as_the_work_time_it_was_given() {
    let (mut s, a) = exchange("mailbox-work-given");
    let b = another(&mut s, "riley@contoso.example");
    // Both mailboxes are known (agreed) before the change here.
    let old = mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0);
    said(&mut s, &a, Some(old.clone()));
    said(&mut s, &b, Some(old.clone()));
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    work_jobs(&mut s);
    answer(&mut s, &a, Some(old.clone()), false);
    answer(&mut s, &b, Some(old), false);
    assert_eq!(work_jobs(&mut s).len(), 2, "both written");
    // Kept its own way: agreed as given, not written again.
    let kept = mailbox(MONDAY_TO_FRIDAY, 9 * 60, 16 * 60 + 45, 0);
    answer(&mut s, &a, Some(kept.clone()), true);
    let given = WorkPeriod { start: 9 * 60, ..WorkPeriod::default() };
    assert_eq!(s.prefs.calendar_look.mailbox_work.get(&a).map(|w| (w.local, w.mailbox.clone())), Some((given, kept.clone())));
    said(&mut s, &a, Some(kept.clone()));
    assert_eq!((work_jobs(&mut s), s.work_time().end), (vec![], 17 * 60), "neither changed since");
    // Changed in a's Outlook while b's write was on its way: taken.
    let outlook = mailbox(MONDAY_TO_FRIDAY, 7 * 60, 15 * 60, 0);
    said(&mut s, &a, Some(outlook.clone()));
    assert_eq!(s.work_time().start, 7 * 60);
    // b's answer: agreed as the work time it was given, then read again to be given the newer.
    let ours = mailbox(MONDAY_TO_FRIDAY, 9 * 60, 17 * 60, 0);
    answer(&mut s, &b, Some(ours.clone()), true);
    assert_eq!(s.prefs.calendar_look.mailbox_work.get(&b).map(|w| w.local), Some(given));
    assert_eq!(work_jobs(&mut s), [(b.clone(), None, None)]);
    answer(&mut s, &b, Some(ours.clone()), false);
    assert_eq!(work_jobs(&mut s), [(b, Some(outlook), Some(ours))]);
    done(s);
}

/// A zone's offset is worked out with saturating arithmetic: spans open to the end of time, or
/// from its start, in a zone kept by its bias and changes of clocks alone, never overflow.
#[test]
fn work_zone_offset_is_worked_out_with_saturating_arithmetic() {
    let (mut s, id) = in_paris("mailbox-work-saturating");
    let unnamed = WorkZone { name: None, ..sydney() };
    said(&mut s, &id, Some(WorkHours { periods: vec![WorkPeriod::default()], zone: unnamed.clone() }));
    assert_eq!(s.prefs.calendar_look.work_zone, Some(unnamed));
    for (from, to) in [(MONDAY, i64::MAX), (i64::MIN, MONDAY), (i64::MIN, i64::MAX), (i64::MAX - DAY, i64::MAX)] {
        assert!(s.work_spans(from, to).len() <= 2 * 400, "{from}..{to}");
    }
    for t in [i64::MIN, -1, 0, i64::MAX] {
        assert!(s.work_offset_at(t).abs() <= DAY, "{t}");
    }
    // A mailbox's zone no clock could have: nothing panics, whatever's taken.
    let odd = WorkZone { bias: i32::MIN, standard: Some(Default::default()), daylight: Some(Default::default()), name: None };
    said(&mut s, &id, Some(WorkHours { periods: vec![WorkPeriod::default()], zone: odd }));
    assert!(s.work_offset_at(i64::MAX).abs() <= DAY);
    done(s);
}
