// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a server that keeps no work time Quatrelle can read, or takes one written and
//! keeps none, said once ever: kept with the account's calendars, asked again a week later or
//! once the account's settings change, saying nothing; one not reached, said nothing and asked
//! again with the next sync.

use quatrelle_store::Store;

use super::*;

/// How long a server found to keep none is let be.
const WEEK: i64 = 7 * 86_400;

/// The answer to the account's latest ask: `error`.
fn failed(s: &mut Session, id: &str, error: &str) {
    let request = s.work_sync.asked.get(id).map_or(0, |a| a.0);
    s.apply(Event::WorkTime { account: id.into(), request, work: None, error: Some(error.into()), written: false });
}

/// The session open again on the same data folder, at the same time.
fn reopened(s: Session) -> Session {
    let (root, now) = (s.store.as_ref().unwrap().root().to_path_buf(), s.clock.now);
    drop(s);
    let mut s = Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(now, 0));
    s.take_jobs();
    s
}

/// A server that keeps no work time Quatrelle can read (grommunio refusing the configuration, a
/// document it can't read) is said once, ever: not asked again for a week, whatever asks, nor said
/// again in the next run; a week later, or once the account's settings change, asked again,
/// saying nothing; once it keeps one, as any other. One not reached (offline) is said nothing, and
/// asked again with the next sync.
#[test]
pub(super) fn a_server_that_keeps_none_is_said_once() {
    let (mut s, id) = exchange("mailbox-work-refused");
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    work_jobs(&mut s);
    let refusal = "the server refused: Unknown request 'GetUserConfiguration'.";
    s.clock.now += READ_EVERY;
    synced(&mut s, &id);
    assert_eq!(work_jobs(&mut s).len(), 1);
    failed(&mut s, &id, refusal);
    assert_eq!(told(&s, KEEPS_NONE), 1, "said");
    // Within the week: not asked, whatever asks (its syncs, the work time changed here).
    for _ in 0..3 {
        s.clock.now += READ_EVERY;
        synced(&mut s, &id);
    }
    s.run("calendar.workHours", &json!({"start": "08:30"})).unwrap();
    assert_eq!(work_jobs(&mut s), [], "not asked within the week");
    assert_eq!(s.work_time().start, 8 * 60 + 30, "the one set here stays");
    // The next run: nothing said, nothing asked.
    let mut s = reopened(s);
    synced(&mut s, &id);
    assert_eq!((told(&s, KEEPS_NONE), work_jobs(&mut s)), (0, vec![]), "kept from the run before");
    // A week later: asked again; refusing again says nothing, and it's let be another week.
    s.clock.now += WEEK;
    synced(&mut s, &id);
    assert_eq!(work_jobs(&mut s).len(), 1, "a week later");
    failed(&mut s, &id, refusal);
    s.clock.now += READ_EVERY;
    synced(&mut s, &id);
    assert_eq!((told(&s, KEEPS_NONE), work_jobs(&mut s)), (0, vec![]), "not said again, nor asked");
    // Its settings changed: asked again with the next sync, saying nothing.
    let mut config = s.account(&id).unwrap().config.clone();
    config.username = "zoe.other".into();
    s.update_account(config, None).unwrap();
    work_jobs(&mut s);
    synced(&mut s, &id);
    assert_eq!(work_jobs(&mut s).len(), 1, "asked again once its settings changed");
    failed(&mut s, &id, refusal);
    assert_eq!(told(&s, KEEPS_NONE), 0, "not said again");
    // Keeping one at last: as any other mailbox, read again within the hour no more.
    s.clock.now += WEEK;
    synced(&mut s, &id);
    work_jobs(&mut s);
    answer(&mut s, &id, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60 + 30, 17 * 60, 0)), false);
    s.clock.now += READ_EVERY;
    synced(&mut s, &id);
    assert_eq!(work_jobs(&mut s).len(), 1, "an hour later");
    // Not reached: nothing said, asked again with the next sync.
    let (mut s, id) = exchange("mailbox-work-offline");
    synced(&mut s, &id);
    work_jobs(&mut s);
    failed(&mut s, &id, &format!("{WORK_TIME_UNREACHED}: the account is offline"));
    assert!(!s.notices.iter().any(|n| n.text.contains("work time")), "{:?}", s.notices);
    synced(&mut s, &id);
    assert_eq!(work_jobs(&mut s).len(), 1, "asked again");
    done(s);
}

/// A server that takes the work time written and reads back none keeps none Quatrelle can use:
/// said once, and not written again and again (once in three reads).
#[test]
pub(super) fn a_write_taken_and_not_kept_is_said_once() {
    let (mut s, id) = exchange("mailbox-work-not-kept");
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    work_jobs(&mut s);
    let mut writes = 0;
    for _ in 0..3 {
        s.clock.now += READ_EVERY;
        synced(&mut s, &id);
        if work_jobs(&mut s).is_empty() {
            continue;
        }
        answer(&mut s, &id, None, false);
        let asks = work_jobs(&mut s);
        if asks.iter().any(|(_, set, _)| set.is_some()) {
            writes += 1;
            answer(&mut s, &id, None, true);
        }
    }
    assert_eq!((writes, told(&s, KEEPS_NONE)), (1, 1), "written once, said once");
    done(s);
}
