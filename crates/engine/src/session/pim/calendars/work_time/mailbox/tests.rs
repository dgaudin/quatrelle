// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the work time an Exchange mailbox keeps, taken or written over as the rules say;
//! and a Microsoft 365 one's (Graph), by the same rules.

use std::cell::Cell;

use serde_json::json;

use super::*;
use crate::tests::{NOW, done, temp};

const MONDAY_TO_FRIDAY: u8 = 0b001_1111;
const TAKEN: &str = "Work time taken from your mailbox";
const KEEPS_NONE: &str = "The server of zoe@contoso.example keeps no work time we can read: the one set here stays";

thread_local! {
    /// Whether the accounts a test adds are Microsoft 365 ones (Graph) rather than Exchange ones
    /// (EWS): the rules are tried on both.
    static GRAPH: Cell<bool> = const { Cell::new(false) };
}

/// An Exchange account (EWS, or Graph when the rules are tried on Microsoft 365), this computer
/// at UTC, its jobs so far taken.
fn exchange(name: &str) -> (Session, String) {
    let name = if GRAPH.get() { format!("{name}-graph") } else { name.to_string() };
    let mut s = Session::open(Some(temp(&name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = another(&mut s, "zoe@contoso.example");
    (s, id)
}

/// Another Exchange account in `s` (or Microsoft 365 one), its jobs so far taken.
fn another(s: &mut Session, email: &str) -> String {
    let server = if GRAPH.get() {
        json!({"email": email, "password": "pw", "graph": "https://graph.example.org/v1.0"})
    } else {
        json!({"email": email, "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"})
    };
    let id = s.run("account.add", &server).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    id
}

/// The work time jobs asked for since the last look: (account, what's to be written, over what).
fn work_jobs(s: &mut Session) -> Vec<(String, Option<WorkHours>, Option<WorkHours>)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| if let Job::WorkTime { account, set, seen, .. } = j { Some((account, set, seen)) } else { None })
        .collect()
}

/// A mailbox's work time, as its server gives it: hours in a zone `east` minutes from UTC.
fn mailbox(days: u8, start: u16, end: u16, east: i32) -> WorkHours {
    WorkHours { periods: vec![WorkPeriod { days, start, end }], zone: WorkZone { bias: -east, ..WorkZone::default() } }
}

/// A read of an account's mailbox asked now (as the hourly one is), its request.
fn asked(s: &mut Session, id: &str) -> u64 {
    s.work_sync.requests += 1;
    s.work_sync.asked.insert(id.into(), (s.work_sync.requests, None));
    s.work_sync.requests
}

/// A read asked now, answered with `work`.
fn said(s: &mut Session, id: &str, work: Option<WorkHours>) {
    let request = asked(s, id);
    s.apply(Event::WorkTime { account: id.into(), request, work, error: None, written: false });
}

/// The answer to the account's latest ask (`written`: a write's, done).
fn answer(s: &mut Session, id: &str, work: Option<WorkHours>, written: bool) {
    let request = s.work_sync.asked.get(id).map_or(0, |a| a.0);
    s.apply(Event::WorkTime { account: id.into(), request, work, error: None, written });
}

/// How many notices say `text`.
fn told(s: &Session, text: &str) -> usize {
    s.notices.iter().filter(|n| n.text == text).count()
}

fn synced(s: &mut Session, id: &str) {
    s.apply(Event::DavSynced { account: id.into(), sync: Box::default() });
}

/// Met for the first time, the work time as it starts gives way to the first mailbox's, moved
/// from the mailbox's zone to this computer's; nothing is written. Read with the calendar, once
/// an hour at most.
#[test]
fn the_first_mailbox_met_gives_its_work_time_till_set_here() {
    let (mut s, id) = exchange("mailbox-work-first");
    synced(&mut s, &id);
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)]);
    synced(&mut s, &id);
    assert_eq!(work_jobs(&mut s), [], "not again within the hour");
    // Tuesday to Saturday, 09:00 to 18:00 an hour east of here: 08:00 to 17:00 here.
    let tue_sat = 0b011_1110;
    answer(&mut s, &id, Some(mailbox(tue_sat, 9 * 60, 18 * 60, 60)), false);
    assert_eq!(s.work_time(), WorkPeriod { days: tue_sat, start: 8 * 60, end: 17 * 60 });
    assert_eq!(work_jobs(&mut s), [], "nothing written");
    assert_eq!(told(&s, TAKEN), 1);
    assert!(!s.prefs.calendar_look.work_set, "taken, not set here");
    assert_eq!(s.prefs.calendar_look.mailbox_work.get(&id).map(|a| a.local), Some(s.work_time()), "agreed");
    // Hours off the half hour are kept as they are: rounded, they'd be written back each hour.
    said(&mut s, &id, Some(mailbox(tue_sat, 9 * 60 + 15, 18 * 60, 60)));
    assert_eq!((s.work_time().start, work_jobs(&mut s)), (8 * 60 + 15, vec![]));
    s.clock.now += READ_EVERY;
    synced(&mut s, &id);
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)], "an hour later");
    // A zone so far off its hours fall past midnight here: taken as they are, in its zone
    // (`tests/zones.rs`); nothing written.
    let (mut s, id) = exchange("mailbox-work-far");
    let far = mailbox(MONDAY_TO_FRIDAY, 9 * 60, 18 * 60, -600);
    said(&mut s, &id, Some(far.clone()));
    assert_eq!((s.work_time().start, s.prefs.calendar_look.work_zone.clone(), work_jobs(&mut s)), (9 * 60, Some(far.zone), vec![]));
    done(s);
}

/// Changed here once a mailbox is known, the work time wins over the mailbox's: written over it,
/// in its own zone, over what was read; a mailbox that has none gets it in this computer's zone.
/// What the server keeps once written is agreed on.
#[test]
fn once_set_here_ours_is_written_over_the_mailboxs() {
    let (mut s, id) = exchange("mailbox-work-mine");
    let theirs = mailbox(MONDAY_TO_FRIDAY, 9 * 60, 17 * 60, 60);
    said(&mut s, &id, Some(theirs.clone()));
    s.run("calendar.workHours", &json!({"start": "09:30"})).unwrap();
    assert!(s.prefs.calendar_look.work_set);
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)], "read at once, to be written over");
    answer(&mut s, &id, Some(theirs.clone()), false);
    let ours = mailbox(MONDAY_TO_FRIDAY, 10 * 60 + 30, 17 * 60, 60);
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(ours.clone()), Some(theirs))]);
    assert_eq!(s.work_time().start, 9 * 60 + 30, "Quatrelle's kept");
    assert_eq!(told(&s, TAKEN), 1, "taken when first read, not by the write");
    answer(&mut s, &id, Some(ours), true);
    assert_eq!(work_jobs(&mut s), []);
    assert_eq!(s.prefs.calendar_look.mailbox_work.get(&id).map(|a| a.local), Some(s.work_time()), "agreed");

    // None set in Outlook: Quatrelle's, in this computer's zone, once it was set here.
    let (mut s, id) = exchange("mailbox-work-none");
    said(&mut s, &id, None);
    assert_eq!(work_jobs(&mut s), [], "never set here: nothing to give");
    s.run("calendar.workHours", &json!({"start": "08:30"})).unwrap();
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)]);
    answer(&mut s, &id, None, false);
    let here = WorkHours { periods: vec![WorkPeriod { start: 8 * 60 + 30, ..WorkPeriod::default() }], zone: s.local_work_zone() };
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(here), None)]);
    // Days with hours of their own: the mailbox gets the earliest start and the latest end.
    s.run("calendar.workHours", &json!({"eachDay": true})).unwrap();
    s.run("calendar.workHours", &json!({"day": 4, "start": "07:00", "end": "13:00"})).unwrap();
    work_jobs(&mut s);
    answer(&mut s, &id, None, false);
    let summary = WorkPeriod { start: 7 * 60, end: 17 * 60, ..WorkPeriod::default() };
    assert_eq!(work_jobs(&mut s).first().and_then(|(_, set, _)| set.as_ref()).map(|w| w.periods.clone()), Some(vec![summary]));
    done(s);
}

/// Agreed once, a work time changed in Outlook alone is taken (and said); every day's hours
/// with it.
#[test]
fn changed_in_outlook_alone_is_taken() {
    let (mut s, id) = exchange("mailbox-work-outlook");
    said(&mut s, &id, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0)));
    assert_eq!((told(&s, TAKEN), s.prefs.calendar_look.mailbox_work.get(&id).map(|a| a.local)), (0, Some(WorkPeriod::default())), "the same: agreed");
    said(&mut s, &id, Some(mailbox(0b000_1111, 7 * 60, 15 * 60, 0)));
    assert_eq!(s.work_time(), WorkPeriod { days: 0b000_1111, start: 7 * 60, end: 15 * 60 });
    assert_eq!((told(&s, TAKEN), work_jobs(&mut s)), (1, vec![]));
    assert!(!s.prefs.calendar_look.work_set, "still not set here");
    done(s);
}

/// Agreed once, a work time changed here is written over the mailbox's, changed in Outlook or not.
#[test]
fn changed_here_or_in_both_is_written() {
    let (mut s, id) = exchange("mailbox-work-here");
    said(&mut s, &id, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0)));
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)]);
    let theirs = mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0);
    answer(&mut s, &id, Some(theirs.clone()), false);
    let ours = mailbox(MONDAY_TO_FRIDAY, 9 * 60, 17 * 60, 0);
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(ours.clone()), Some(theirs))]);
    answer(&mut s, &id, Some(ours), true);
    // Changed in both places since: Quatrelle's.
    s.run("calendar.workHours", &json!({"end": "16:00"})).unwrap();
    work_jobs(&mut s);
    let both = mailbox(MONDAY_TO_FRIDAY, 6 * 60, 12 * 60, 0);
    answer(&mut s, &id, Some(both.clone()), false);
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(mailbox(MONDAY_TO_FRIDAY, 9 * 60, 16 * 60, 0)), Some(both))]);
    assert_eq!((s.work_time().start, s.work_time().end, told(&s, TAKEN)), (9 * 60, 16 * 60, 0));
    // Outlook changed it again before the write: nothing written, and what the mailbox says now,
    // the newer change, is taken rather than written over at once.
    let newer = mailbox(MONDAY_TO_FRIDAY, 10 * 60, 14 * 60, 0);
    answer(&mut s, &id, Some(newer), false);
    assert_eq!((s.work_time().start, s.work_time().end, work_jobs(&mut s)), (10 * 60, 14 * 60, vec![]));
    assert_eq!(told(&s, TAKEN), 1);
    done(s);
}

/// Taken from the first mailbox met, the work time isn't written over a second's (nor one
/// removed and added again), and a change taken from one isn't written to the other.
#[test]
fn a_second_account_is_left_as_it_is() {
    let (mut s, a) = exchange("mailbox-work-two");
    said(&mut s, &a, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 16 * 60, 0)));
    let b = another(&mut s, "riley@contoso.example");
    let theirs = mailbox(0b011_1110, 12 * 60, 20 * 60, 0);
    said(&mut s, &b, Some(theirs.clone()));
    assert_eq!((work_jobs(&mut s), s.work_time().start, told(&s, TAKEN)), (vec![], 8 * 60, 1), "each keeps its own");
    // Changed in the first one's Outlook: taken, and not written to the second.
    said(&mut s, &a, Some(mailbox(MONDAY_TO_FRIDAY, 7 * 60, 15 * 60, 0)));
    assert_eq!(s.work_time().start, 7 * 60);
    said(&mut s, &b, Some(theirs.clone()));
    assert_eq!(work_jobs(&mut s), []);
    // Removed and added again: met as a second mailbox is, left as it is.
    s.run("account.remove", &json!({"account": b})).unwrap();
    assert!(!s.prefs.calendar_look.mailbox_work.contains_key(&b));
    let b = another(&mut s, "riley@contoso.example");
    said(&mut s, &b, Some(theirs));
    assert_eq!((work_jobs(&mut s), s.work_time().start), (vec![], 7 * 60));
    done(s);
}

/// An answer to an ask that's no longer the account's latest is let go: one superseded, or one
/// still on its way when the account was removed and added again under its id.
#[test]
fn an_answer_to_an_older_request_is_let_go() {
    let (mut s, id) = exchange("mailbox-work-older");
    synced(&mut s, &id);
    let Some(Job::WorkTime { request: old, .. }) = s.take_jobs().into_iter().find(|j| matches!(j, Job::WorkTime { .. })) else {
        panic!("no read asked")
    };
    s.run("account.remove", &json!({"account": id})).unwrap();
    // (Its id is given again only once the settings, which count them, are lost.)
    s.prefs.accounts_gone = 0;
    let again = another(&mut s, "zoe@contoso.example");
    assert_eq!(again, id, "the same id");
    s.apply(Event::WorkTime { account: id.clone(), request: old, work: Some(mailbox(0b111_1111, 6 * 60, 22 * 60, 0)), error: None, written: false });
    assert_eq!((s.work_time(), told(&s, TAKEN)), (WorkPeriod::default(), 0), "the removed account's answer");
    // Two asks: the first one's answer is let go, the second's taken.
    let first = asked(&mut s, &id);
    let second = asked(&mut s, &id);
    s.apply(Event::WorkTime {
        account: id.clone(),
        request: first,
        work: Some(mailbox(0b111_1111, 6 * 60, 22 * 60, 0)),
        error: None,
        written: false,
    });
    assert_eq!(s.work_time(), WorkPeriod::default());
    s.apply(Event::WorkTime {
        account: id.clone(),
        request: second,
        work: Some(mailbox(0b111_1111, 6 * 60, 22 * 60, 0)),
        error: None,
        written: false,
    });
    assert_eq!(s.work_time().start, 6 * 60);
    done(s);
}

/// A read that finds what was agreed writes nothing, whether the work time was set here or not;
/// nor does an account whose server keeps none ask.
#[test]
fn nothing_is_written_by_a_plain_read() {
    let (mut s, id) = exchange("mailbox-work-plain");
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    work_jobs(&mut s);
    let ours = mailbox(MONDAY_TO_FRIDAY, 9 * 60, 17 * 60, 0);
    answer(&mut s, &id, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0)), false);
    work_jobs(&mut s);
    answer(&mut s, &id, Some(ours.clone()), true);
    for _ in 0..3 {
        s.clock.now += READ_EVERY;
        synced(&mut s, &id);
        let asks = work_jobs(&mut s);
        assert_eq!(asks, [(id.clone(), None, None)], "read, nothing to write");
        answer(&mut s, &id, Some(ours.clone()), false);
        assert_eq!(work_jobs(&mut s), [], "agreed: nothing written");
    }
    // The drawing alone (only the working hours) isn't a change of the work time.
    s.run("calendar.workHours", &json!({"only": true})).unwrap();
    assert_eq!(work_jobs(&mut s), []);
    // An IMAP account's server keeps none: never asked.
    let mut s = Session::open(
        Some(temp(if GRAPH.get() { "mailbox-work-imap-graph" } else { "mailbox-work-imap" })),
        quatrelle_model::dates::Clock::new(NOW, 0),
    );
    let imap = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    synced(&mut s, &imap);
    s.run("calendar.workHours", &json!({"start": "09:30"})).unwrap();
    assert_eq!(work_jobs(&mut s), []);
    done(s);
}

/// Hours set here before the mailbox was ever read (a setting saved by an older version, which
/// never wrote to a server) never overwrite what the mailbox keeps: the mailbox is taken, as in
/// Outlook; a change made here once the mailbox is known is written.
#[test]
fn hours_set_before_the_mailbox_was_known_are_never_written() {
    let (mut s, id) = exchange("mailbox-work-old-setting");
    let (prefs, _) = Prefs::from_saved(&json!({"calendarLook": {"workStart": 510}})).unwrap();
    s.prefs = prefs;
    assert!(!s.prefs.calendar_look.work_set, "an old setting is not a change made here");
    let theirs = mailbox(MONDAY_TO_FRIDAY, 9 * 60, 18 * 60, 0);
    said(&mut s, &id, Some(theirs));
    assert_eq!(work_jobs(&mut s), [], "nothing written over the mailbox's hours");
    assert_eq!(s.work_time(), WorkPeriod { days: MONDAY_TO_FRIDAY, start: 9 * 60, end: 18 * 60 });
    assert_eq!(told(&s, TAKEN), 1);
    s.run("calendar.workHours", &json!({"start": "10:00"})).unwrap();
    assert_eq!(work_jobs(&mut s).len(), 1, "read at once, to be written over");
    answer(&mut s, &id, Some(mailbox(MONDAY_TO_FRIDAY, 9 * 60, 18 * 60, 0)), false);
    let sets: Vec<_> = work_jobs(&mut s).into_iter().filter_map(|(_, set, _)| set).collect();
    assert_eq!(sets, [mailbox(MONDAY_TO_FRIDAY, 10 * 60, 18 * 60, 0)]);
    done(s);
}

/// An account added after the work time was changed here is met as a new mailbox: nothing is
/// written over its hours.
#[test]
fn an_account_added_after_a_change_here_is_not_written_over() {
    let (mut s, a) = exchange("mailbox-work-second-late");
    said(&mut s, &a, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0)));
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    assert!(s.prefs.calendar_look.work_set);
    work_jobs(&mut s);
    let b = another(&mut s, "riley@contoso.example");
    said(&mut s, &b, Some(mailbox(0b011_1110, 12 * 60, 20 * 60, 0)));
    assert_eq!(work_jobs(&mut s), [], "the new mailbox keeps its hours");
    let (mut s, _) = exchange("mailbox-work-first-late");
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    work_jobs(&mut s);
    let b = another(&mut s, "riley@contoso.example");
    said(&mut s, &b, Some(mailbox(0b011_1110, 12 * 60, 20 * 60, 0)));
    assert_eq!(work_jobs(&mut s), [], "never written on a first meeting");
    done(s);
}

/// The work time an Exchange mailbox keeps is seen by colleagues: an agent asks before changing it.
#[test]
fn an_agent_asks_before_changing_the_work_time() {
    let (s, _) = exchange("mailbox-work-asks");
    let asks = s.registry().get("calendar.workHours").and_then(|spec| spec.asks);
    assert!(asks.is_some_and(|asks| asks(&s, &json!({"start": "09:00"}))));
    done(s);
}

/// A Microsoft 365 mailbox keeps its work time too (Graph's `mailboxSettings.workingHours`):
/// every rule above holds for it as it does for an Exchange one.
#[test]
fn graph_account_follows_the_same_rules() {
    GRAPH.set(true);
    let (s, id) = exchange("mailbox-work-is-graph");
    assert!(s.account(&id).is_some_and(|a| a.config.graph.is_some() && a.config.ews.is_none()), "a Graph account");
    done(s);
    the_first_mailbox_met_gives_its_work_time_till_set_here();
    once_set_here_ours_is_written_over_the_mailboxs();
    changed_in_outlook_alone_is_taken();
    changed_here_or_in_both_is_written();
    a_second_account_is_left_as_it_is();
    an_answer_to_an_older_request_is_let_go();
    unkept::a_server_that_keeps_none_is_said_once();
    unkept::a_write_taken_and_not_kept_is_said_once();
    nothing_is_written_by_a_plain_read();
    an_agent_asks_before_changing_the_work_time();
    hours_set_before_the_mailbox_was_known_are_never_written();
    an_account_added_after_a_change_here_is_not_written_over();
    zones::a_far_mailboxs_hours_keep_its_zone();
    zones::hours_that_fit_are_moved_into_this_computers_zone();
    zones::put_back_in_this_computers_zone();
    zones::a_change_of_clocks_in_one_zone_is_not_a_change_in_outlook();
    zones::one_work_time_serves_several_mailboxes_as_they_are();
    zones::a_refused_write_is_taken_and_given_to_the_others_once();
    zones::a_write_answer_is_agreed_as_the_work_time_it_was_given();
}

mod caldav;
mod unkept;
mod zones;
