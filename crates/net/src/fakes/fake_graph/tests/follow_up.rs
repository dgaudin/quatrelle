// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A follow-up marked complete over the fake Graph server: Graph's one `flagStatus` holds both
//! the flag and the follow-up marked complete (`complete`, with its `completedDateTime`).

use quatrelle_model::{FOLLOW_UP_COMPLETE, FieldChange, Flag, Op};

use super::*;

/// Marked complete in Outlook, a message comes in complete, on the day Graph says; marked
/// complete here (the flag off, then the keyword on), Graph says complete; its Undo (the keyword
/// off, then the flag on) flagged; flagged again in Outlook, flagged here at the next sync.
#[test]
fn a_follow_up_marked_complete_goes_both_ways() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let done = d.deliver(&inbox, b"From: a@x.example\r\nSubject: done\r\n\r\nx\r\n", false, "2024-05-01T09:00:00Z");
    let flagged = d.deliver(&inbox, b"From: a@x.example\r\nSubject: flagged\r\n\r\nx\r\n", false, "2024-05-02T09:00:00Z");
    for m in d.messages.iter_mut() {
        if m.id == done {
            m.complete = Some("2026-10-30T09:12:00.0000000".into());
        }
        m.flagged = m.id == flagged;
    }
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-follow-up-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    let opts = crate::sync::SyncOptions { prefetch: 0, ..Default::default() };
    let sync = |st: &mut crate::jmap::State| crate::graph::sync_folder(&c, st, &store, "a1", "INBOX", &opts).unwrap();
    let msg = |subject: &str| store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == subject).cloned().unwrap();
    let on_server = |id: &str| server.data.lock().unwrap().message(id).map(|m| (m.flagged, m.complete.is_some())).unwrap();
    let at = |text: &str| crate::jmap::utc_date(text).unwrap();

    sync(&mut st);
    let m = msg("done");
    assert!(m.flags.follow_up_complete() && m.flags.completed == at("2026-10-30T09:12:00Z"), "{:?}", m.flags);
    assert!(msg("flagged").flags.flagged);

    let keys = vec![msg("flagged").key];
    let flag = |on| Op::SetFlag { keys: keys.clone(), flag: Flag::Flagged, on, all: false };
    let complete = |on| Op::SetKeyword { keys: keys.clone(), keyword: FOLLOW_UP_COMPLETE.into(), on, name: None };
    let apply = |st: &crate::jmap::State, op: Op| crate::graph::apply_remote(&c, st, &op).unwrap();
    apply(&st, flag(false));
    apply(&st, complete(true));
    assert_eq!(on_server(&flagged), (false, true), "complete");
    sync(&mut st);
    let m = msg("flagged");
    assert!(m.flags.follow_up_complete() && m.flags.completed == at("2026-11-05T10:00:00Z"), "{:?}", m.flags);
    apply(&st, complete(false));
    apply(&st, flag(true));
    assert_eq!(on_server(&flagged), (true, false), "flagged again");
    sync(&mut st);
    let m = msg("flagged");
    assert!(m.flags.flagged && !m.flags.has(FOLLOW_UP_COMPLETE) && m.flags.completed == 0, "{:?}", m.flags);

    // In Outlook: the one done flagged again.
    if let Some(m) = server.data.lock().unwrap().messages.iter_mut().find(|m| m.id == done) {
        (m.flagged, m.complete) = (true, None);
    }
    sync(&mut st);
    let m = msg("done");
    assert!(m.flags.flagged && !m.flags.has(FOLLOW_UP_COMPLETE) && m.flags.completed == 0, "{:?}", m.flags);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A follow-up's start and due dates, as Graph keeps them (`message.flag.startDateTime`,
/// `dueDateTime`), read and written; Graph has no reminder on a flag, so none is sent.
#[test]
fn follow_up_dates_go_both_ways_and_no_reminder_is_sent() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let id = d.deliver(&inbox, b"From: a@x.example\r\nSubject: due\r\n\r\nx\r\n", true, "2024-05-01T09:00:00Z");
    for m in d.messages.iter_mut().filter(|m| m.id == id) {
        m.flagged = true;
        m.start = Some("2026-11-02T00:00:00.0000000".into());
        m.due = Some("2026-11-06T00:00:00.0000000".into());
    }
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-follow-up-dates-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    let opts = crate::sync::SyncOptions { prefetch: 0, ..Default::default() };
    let at = |text: &str| crate::jmap::utc_date(text).unwrap();

    // A date at midnight UTC, as Microsoft To Do writes it: that day, whatever the zone.
    crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let m = store.load_folder("a1", "INBOX").unwrap().messages[0].clone();
    assert_eq!(
        (m.flags.follow_up.start, m.flags.follow_up.due, m.flags.follow_up.reminder),
        (at("2026-11-02T00:00:00Z"), at("2026-11-06T00:00:00Z"), 0),
        "{:?}",
        m.flags.follow_up
    );

    // Set here: Graph gets both, and no reminder (it has nowhere for one). A day goes as
    // its date at midnight UTC: Microsoft To Do and Outlook show the date as written, the day
    // before's when it was sent as the instant the day starts east of UTC.
    let start = at("2026-12-01T00:00:00Z");
    let due = at("2026-12-04T00:00:00Z");
    let keys = vec![m.key];
    crate::graph::apply_remote(
        &c,
        &st,
        &Op::SetFollowUp {
            keys: keys.clone(),
            start: Some(FieldChange::Set(start)),
            due: Some(FieldChange::Set(due)),
            reminder: Some(FieldChange::Set(at("2026-12-04T08:30:00Z"))),
            title: None,
        },
    )
    .unwrap();
    {
        let d = server.data.lock().unwrap();
        let m = d.message(&id).unwrap();
        assert_eq!(
            (m.start.as_deref().and_then(crate::jmap::utc_date), m.due.as_deref().and_then(crate::jmap::utc_date)),
            (Some(start), Some(due)),
            "{m:?}"
        );
    }
    crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let m = store.load_folder("a1", "INBOX").unwrap().messages[0].clone();
    assert_eq!((m.flags.follow_up.start, m.flags.follow_up.due, m.flags.follow_up.reminder), (start, due, 0), "{:?}", m.flags.follow_up);

    // Taken off here: Graph has none.
    crate::graph::apply_remote(
        &c,
        &st,
        &Op::SetFollowUp { keys, start: Some(FieldChange::Clear), due: Some(FieldChange::Clear), reminder: Some(FieldChange::Clear), title: None },
    )
    .unwrap();
    let d = server.data.lock().unwrap();
    let m = d.message(&id).unwrap();
    assert!(m.start.is_none() && m.due.is_none(), "{m:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Marked complete in Outlook before this version read Graph's `complete`: Graph lists every
/// kept message's flag at each sync, so the next ordinary sync ticks it, with no pass of its own.
#[test]
fn a_follow_up_completed_before_this_version_is_ticked_at_the_next_sync() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let done = d.deliver(&inbox, b"From: a@x.example\r\nSubject: done\r\n\r\nx\r\n", false, "2024-05-01T09:00:00Z");
    for m in d.messages.iter_mut().filter(|m| m.id == done) {
        m.complete = Some("2026-10-30T09:12:00.0000000".into());
    }
    let server = serve(d);
    let store = crate::fake::tests_store("graph-ticks-before");
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    let opts = crate::sync::SyncOptions { prefetch: 0, ..Default::default() };
    crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    // As the version before left it.
    let mut fs = store.load_folder("a1", "INBOX").unwrap();
    for m in fs.messages.iter_mut() {
        m.flags.set_keyword(FOLLOW_UP_COMPLETE, false);
        m.flags.completed = 0;
    }
    store.save_folder("a1", "INBOX", &fs).unwrap();
    st.deltas.clear(); // a cache from before the delta queries: listed whole again
    let r = crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let m = store.load_folder("a1", "INBOX").unwrap().messages.remove(0);
    assert!(m.flags.follow_up_complete() && m.flags.completed > 0 && r.changed == 1, "{:?} {r:?}", m.flags);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Graph refuses a due date without a start one ("To set the due date, you must also specify
/// the startDateTime", a 400) when the message has no start yet — the fake refuses it too. A
/// due-only change is written as it is: the engine is what pairs it with the same start, and
/// only when the server has no start; a message that already has one takes the due alone and
/// keeps its start.
#[test]
fn a_due_date_alone_is_refused_without_a_start_and_kept_with_one() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let id = d.deliver(&inbox, b"From: a@x.example\r\nSubject: due only\r\n\r\nx\r\n", false, "2024-05-01T09:00:00Z");
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-due-only-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    let opts = crate::sync::SyncOptions { prefetch: 0, ..Default::default() };
    crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let m = store.load_folder("a1", "INBOX").unwrap().messages.into_iter().find(|m| m.subject == "due only").unwrap();
    let at = |text: &str| crate::jmap::utc_date(text).unwrap();

    // The rule itself: a PATCH setting dueDateTime alone on a message with no start is a 400.
    {
        let body = serde_json::to_vec(&json!({"flag": {"dueDateTime": {"dateTime": "2026-12-04T00:00:00", "timeZone": "UTC"}}})).unwrap();
        let (status, _, _) = server.data.lock().unwrap().route("PATCH", &format!("/me/messages/{id}"), &body, &server.base);
        assert_eq!(status, 400, "Graph refuses a due date without a start one");
    }

    // A due-only change from here on a message with no start: written as it is, so Graph
    // refuses it — pairing it with the same start is the engine's rule, not the transport's.
    let due = at("2026-12-04T00:00:00Z");
    let r = crate::graph::apply_remote(
        &c,
        &st,
        &Op::SetFollowUp { keys: vec![m.key.clone()], start: None, due: Some(FieldChange::Set(due)), reminder: None, title: None },
    );
    assert!(r.is_err(), "a due-only change on a startless message is refused: {r:?}");

    // The message has a start now; a due-only change is accepted and the start stays as it is.
    let start0 = at("2026-11-20T00:00:00Z");
    crate::graph::apply_remote(
        &c,
        &st,
        &Op::SetFollowUp { keys: vec![m.key.clone()], start: Some(FieldChange::Set(start0)), due: None, reminder: None, title: None },
    )
    .unwrap();
    crate::graph::apply_remote(
        &c,
        &st,
        &Op::SetFollowUp { keys: vec![m.key.clone()], start: None, due: Some(FieldChange::Set(due)), reminder: None, title: None },
    )
    .unwrap();
    {
        let d = server.data.lock().unwrap();
        let mm = d.message(&id).unwrap();
        assert_eq!(
            (mm.start.as_deref().and_then(crate::jmap::utc_date), mm.due.as_deref().and_then(crate::jmap::utc_date)),
            (Some(start0), Some(due)),
            "the due landed alone, the start stayed: {mm:?}"
        );
    }
    // And it reads back as the days they are.
    crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let m = store.load_folder("a1", "INBOX").unwrap().messages.into_iter().find(|m| m.subject == "due only").unwrap();
    assert_eq!((m.flags.follow_up.start, m.flags.follow_up.due), (start0, due), "{:?}", m.flags.follow_up);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An Inbox of `n` messages synced from a server `change`d before: the server, the client, the
/// numbering and the messages' keys.
fn synced(
    name: &str,
    n: u32,
    change: impl FnOnce(&mut Data),
) -> (Server, crate::graph::Client, crate::jmap::State, Vec<quatrelle_model::MessageKey>) {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    for i in 1..=n {
        d.deliver(&inbox, &mail(&format!("Call {i}"), &format!("call{i}")), false, &format!("2024-05-{i:02}T09:00:00Z"));
    }
    change(&mut d);
    let server = serve(d);
    let store = crate::fake::store(name);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    let opts = crate::sync::SyncOptions { prefetch: 0, ..Default::default() };
    crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let keys = store.load_folder("a1", "INBOX").unwrap().messages.iter().map(|m| m.key.clone()).collect();
    (server, c, st, keys)
}

fn flagged(keys: &[quatrelle_model::MessageKey]) -> Op {
    Op::SetFlag { keys: keys.to_vec(), flag: Flag::Flagged, on: true, all: false }
}

/// A message being changed on the server just as its flag is sent (HTTP 412,
/// `ErrorIrresolvableConflict`): the change is sent again, not given up; those not in a conflict
/// aren't sent twice.
#[test]
fn a_change_in_conflict_is_sent_again() {
    let (server, c, st, keys) = synced("graph-conflict", 3, |d| d.patch_conflicts = 2);
    crate::graph::apply_remote(&c, &st, &flagged(&keys)).unwrap();
    let d = server.data.lock().unwrap();
    assert!(d.messages.iter().all(|m| m.flagged), "{:?}", d.messages);
    assert_eq!((d.patch_conflicts, d.calls.iter().filter(|c| c.starts_with("PATCH /me/messages/")).count()), (0, 5));
}

/// A conflict that doesn't pass is said after three tries, not taken as done nor tried for ever;
/// the other messages have their change.
#[test]
fn a_conflict_that_stays_is_said() {
    let (server, c, st, keys) = synced("graph-conflict-stays", 3, |d| d.patch_conflicts = 100);
    let said = crate::graph::apply_remote(&c, &st, &flagged(&keys));
    assert!(matches!(&said, Err(crate::NetError::No(m)) if m.starts_with("HTTP 412")), "{said:?}");
    assert_eq!(server.data.lock().unwrap().patch_conflicts, 91);
}
