// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tests over the fake Graph server.

use std::time::{Duration, Instant};

use quatrelle_model::job::Secret;
use quatrelle_model::{AccountConfig, Event, Flag, Job, Op, SyncStatus};
use quatrelle_store::Store;

use super::*;

mod answers;
mod cached_mode;
mod calendars;
mod events;
mod filing;
mod follow_up;
mod kinds;
mod mailtips;
mod refused_deletes;
mod reminders;
mod renewal;
mod replied;
mod series;
mod syncing;
mod teams;
mod text_first;
fn until(pool: &crate::worker::Pool, what: &str, mut f: impl FnMut(&Event) -> bool) -> Vec<Event> {
    let end = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    while Instant::now() < end {
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            let hit = f(&e);
            seen.push(e);
            if hit {
                return seen;
            }
        }
    }
    panic!("timed out waiting for {what}; saw {seen:?}");
}

fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_contacts_picture_is_fetched() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.contacts.push(json!({"id": "C1", "displayName": "Ana Exemple", "emailAddresses": [{"address": "ana@contoso.example"}]}));
    d.contacts.push(json!({"id": "C2", "displayName": "Ben Ito"}));
    d.contact_photos.push("C1".into());
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let (media, data) = c.contact_photo("C1").unwrap();
    assert_eq!(media, "image/jpeg");
    assert_eq!(data, vec![0xFF, 0xD8, 0xFF]);
    assert!(matches!(c.contact_photo("C2"), Err(crate::NetError::No(_))), "a contact with no picture is an answer, not a broken account");
}

/// Gap #7: searching Microsoft Graph (`$search`, and `$filter` for the read state) for mail
/// past the window.
#[test]
fn graph_is_searched_past_the_window() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let mut ids = Vec::new();
    for n in 1..=25 {
        ids.push(
            d.deliver(
                &inbox,
                &format!(
                    "From: Zoe Park <zoe@x.example>\r\nTo: me@x.example\r\nSubject: Message {n}\r\nMessage-ID: <s{n}@x>\r\n\r\nBody tag{n}.\r\n"
                )
                .into_bytes(),
                n > 5,
                &format!("2024-05-{n:02}T09:00:00Z"),
            ),
        );
    }
    let server = serve(d);
    let account = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    let data = server.data.clone();
    crate::fake::search_the_server_past_the_window("graph-search", account, TOKEN, &|n, read| {
        let mut d = data.lock().unwrap();
        let id = ids[n as usize - 1].clone();
        if read {
            d.messages.iter_mut().filter(|m| m.id == id).for_each(|m| m.read = true);
        } else {
            d.messages.retain(|m| m.id != id);
        }
    });
    let calls = server.data.lock().unwrap().calls.clone();
    assert!(calls.iter().any(|c| c.contains("$search=%22tag3%22")), "{calls:?}");
    assert!(calls.iter().any(|c| c.contains("$filter=isRead%20eq%20false")), "{calls:?}");
}

fn mail(subject: &str, id: &str) -> Vec<u8> {
    format!("From: Zoe Park <zoe@contoso.example>\r\nTo: me@contoso.example\r\nSubject: {subject}\r\nMessage-ID: <{id}@x>\r\n\r\nHello about {subject}.\r\n")
        .into_bytes()
}

/// Someone else's calendar: editable when they let this account edit it (events added, changed
/// and deleted there, not in this mailbox), read-only when they don't.
#[test]
fn other_peoples_calendars_are_written_where_allowed() {
    use quatrelle_model::ical::CalEvent;
    use quatrelle_model::pim::{Pim, StoredEvent, Tombstone, shared_calendar_id};
    let mut d = Data { others: vec![("ana@contoso.example".into(), true), ("ben@contoso.example".into(), false)], ..Default::default() };
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let at = |h: u32| json!({"dateTime": format!("2026-10-20T{h:02}:00:00.0000000")});
    for (id, cal, subject) in [
        ("A1", "user:ana@contoso.example", "Ana's review"),
        ("A2", "user:ana@contoso.example", "Ana's lunch"),
        ("B1", "user:ben@contoso.example", "Ben's call"),
    ] {
        d.events.push(json!({"id": id, "calendar": cal, "iCalUId": id.to_lowercase(), "subject": subject, "start": at(9), "end": at(10)}));
    }
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let (ana, ben) = (shared_calendar_id("ana@contoso.example"), shared_calendar_id("ben@contoso.example"));
    let mut pim = Pim { shared: vec!["ana@contoso.example".into(), "ben@contoso.example".into()], ..Default::default() };
    let first = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    let cals = first.calendars.clone().unwrap();
    let ro = |id: &str| cals.iter().find(|x| x.id == id).map(|x| x.read_only);
    assert_eq!((ro(&ana), ro(&ben)), (Some(false), Some(true)), "Ana lets this account edit, Ben doesn't");
    assert_eq!(first.events.iter().filter(|e| e.calendar == ana).count(), 2);
    // Here: a new event in Ana's calendar, one of hers changed, the other deleted.
    let review = first.events.iter().find(|e| e.event.summary == "Ana's review").cloned().unwrap();
    let lunch = first.events.iter().find(|e| e.event.summary == "Ana's lunch").cloned().unwrap();
    let mut changed = review.clone();
    changed.event.summary = "Ana's review (moved)".into();
    changed.dirty = true;
    pim.events = vec![
        changed,
        StoredEvent {
            calendar: ana.clone(),
            event: CalEvent { uid: "new-1".into(), summary: "Poster check".into(), start: 1_792_000_000, end: 1_792_003_600, ..Default::default() },
            dirty: true,
            ..Default::default()
        },
    ];
    pim.deleted = vec![Tombstone { href: lunch.href.clone(), etag: String::new(), calendar: ana.clone(), notify: false }];
    let second = crate::graph_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let d = server.data.lock().unwrap();
    let in_ana = |subject: &str| d.events.iter().any(|e| e["subject"] == subject && e["calendar"] == "user:ana@contoso.example");
    assert!(in_ana("Ana's review (moved)") && in_ana("Poster check"), "changed and added in Ana's calendar");
    assert!(!d.events.iter().any(|e| e["id"] == "A2"), "deleted from Ana's calendar");
    assert!(d.events.iter().all(|e| e["calendar"] != "CAL1"), "nothing landed in this mailbox's own calendar");
    assert!(second.pushed_events.iter().all(|e| e.calendar == ana), "they stay in Ana's calendar here");
    assert_eq!(second.deleted, [lunch.href]);
}

#[test]
fn exchange_calendars_and_contacts_sync_both_ways() {
    use quatrelle_model::ical::CalEvent;
    use quatrelle_model::pim::{LOCAL, Pim, StoredCard, StoredEvent, Tombstone};
    use quatrelle_model::vcard::{Card, Typed};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.events.push(json!({"id": "OLD", "calendar": "CAL1", "iCalUId": "old", "subject": "Gone", "start": {"dateTime": "2026-10-01T09:00:00.0000000"}, "end": {"dateTime": "2026-10-01T10:00:00.0000000"}}));
    d.events.push(json!({"id": "E1", "calendar": "CAL1", "iCalUId": "standup", "subject": "Stand-up", "changeKey": "x",
        "start": {"dateTime": "2026-10-05T09:00:00.0000000"}, "end": {"dateTime": "2026-10-05T09:15:00.0000000"},
        "recurrence": {"pattern": {"type": "weekly", "interval": 1, "daysOfWeek": ["monday", "wednesday", "friday"]}, "range": {"type": "noEnd"}}}));
    d.contacts.push(json!({"id": "C1", "displayName": "Ana Exemple", "emailAddresses": [{"address": "ana@contoso.example"}]}));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    // Here: a new event and person, and a deleted event.
    let mut pim = Pim::default();
    pim.events.push(StoredEvent {
        calendar: LOCAL.into(),
        event: CalEvent { uid: "local-1".into(), summary: "Poster review".into(), start: 1_792_000_000, end: 1_792_003_600, ..Default::default() },
        dirty: true,
        ..Default::default()
    });
    pim.cards.push(StoredCard {
        book: LOCAL.into(),
        card: Card {
            uid: "p1".into(),
            name: "Ben Ito".into(),
            emails: vec![Typed { value: "ben@contoso.example".into(), kind: String::new() }],
            ..Default::default()
        },
        dirty: true,
        ..Default::default()
    });
    pim.deleted.push(Tombstone { href: "OLD".into(), etag: String::new(), ..Default::default() });
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    {
        let d = server.data.lock().unwrap();
        assert!(!d.events.iter().any(|e| e["id"] == "OLD"), "deleted on the server");
        assert!(d.events.iter().any(|e| e["subject"] == "Poster review" && e["calendar"] == "CAL1"), "new event in the default calendar");
        assert!(d.contacts.iter().any(|c| c["displayName"] == "Ben Ito"));
    }
    assert_eq!(sync.deleted, ["OLD"]);
    assert_eq!(sync.pushed_events[0].calendar, "CAL1");
    assert!(sync.pushed_cards[0].href.starts_with("contact:"));
    // Read back: the recurring stand-up with its rule, both people.
    let standup = sync.events.iter().find(|e| e.event.summary == "Stand-up").unwrap();
    assert_eq!(standup.event.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO,WE,FR"));
    assert_eq!(standup.event.end - standup.event.start, 900);
    assert_eq!(sync.events.len(), 2);
    assert_eq!(sync.cards.len(), 2);
    assert_eq!(sync.calendars.as_ref().map(Vec::len), Some(1));
    assert!(server.data.lock().unwrap().calls.iter().all(|c| !c.contains("contacts/p1")), "a local uid is never sent as an id");
}

/// A Microsoft 365 account gets its Microsoft To Do lists and tasks. Changes go to the task in
/// their list, and a task deleted here is deleted there.
#[test]
fn exchange_tasks_sync_both_ways() {
    use quatrelle_model::pim::{Pim, StoredTask, Task, TaskStatus, Tombstone};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    d.tasks.push(json!({
        "id": "T1", "list": "TL1", "@odata.etag": "old", "title": "From Outlook",
        "body": {"contentType": "text", "content": "Book a room"},
        "status": "waitingOnOthers", "importance": "high",
        "startDateTime": {"dateTime": "2026-10-18T23:00:00.0000000", "timeZone": "UTC"},
        "dueDateTime": {"dateTime": "2026-10-20T23:00:00.0000000", "timeZone": "UTC"},
        "isReminderOn": true, "reminderDateTime": {"dateTime": "2026-10-20T09:00:00.0000000", "timeZone": "UTC"},
        "categories": ["Work"], "lastModifiedDateTime": "2026-10-17T12:00:00Z"
    }));
    d.tasks.push(json!({
        "id": "T-OLD", "list": "TL1", "@odata.etag": "old", "title": "Gone",
        "status": "notStarted", "importance": "normal", "lastModifiedDateTime": "2026-10-17T12:00:00Z"
    }));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let new = StoredTask {
        list: String::new(),
        task: Task {
            uid: "local-task".into(),
            subject: "Send the draft".into(),
            notes: "Before lunch".into(),
            due: Some(1_792_000_000 / 86_400),
            importance: -1,
            ..Default::default()
        },
        dirty: true,
        ..Default::default()
    };
    let pim = Pim { tasks: vec![new], deleted: vec![Tombstone { href: "graph-task:TL1/T-OLD".into(), ..Default::default() }], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    // The default To Do list is the account's own: no other list is listed, and its tasks come
    // in with an empty list. The read itself — not how many lists came — is what puts the
    // account's tasks on To Do, so a default-list-only account syncs all the same.
    assert_eq!(sync.task_lists.as_deref().map(|l| l.len()), Some(0));
    assert!(sync.tasks.is_some(), "To Do was read: its tasks sync even with the default list alone");
    let tasks = sync.tasks.as_ref().unwrap();
    let read = tasks.iter().find(|t| t.task.subject == "From Outlook").unwrap();
    assert_eq!(read.list.as_str(), "");
    assert_eq!(read.task.status, TaskStatus::WaitingOnOthers);
    assert_eq!(read.task.importance, 1);
    assert_eq!(read.task.categories, ["Work"]);
    assert!(read.task.start.is_some() && read.task.due.is_some() && read.task.reminder.is_some());
    assert_eq!(read.task.notes, "Book a room");
    assert_eq!(sync.pushed_tasks.len(), 1);
    assert!(sync.pushed_tasks[0].href.starts_with("graph-task:TL1/"));
    assert_eq!(
        tasks.iter().find(|task| task.task.subject == "Send the draft").map(|task| task.task.uid.as_str()),
        Some("local-task"),
        "the Graph copy keeps the uid of the task made here"
    );
    assert_eq!(sync.deleted, ["graph-task:TL1/T-OLD"]);
    let data = server.data.lock().unwrap();
    assert!(
        data.tasks.iter().any(|t| t["title"] == "Send the draft" && t["body"]["contentType"] == "html" && t["body"]["content"] == "Before lunch")
    );
    assert!(!data.tasks.iter().any(|t| t["id"] == "T-OLD"));

    // The server's task changed here: PATCH, rather than another item.
    drop(data);
    let changed = StoredTask {
        task: Task {
            status: TaskStatus::Completed,
            percent: 100,
            completed: Some(1_792_000_100 / 86_400),
            subject: "Finished".into(),
            ..read.task.clone()
        },
        dirty: true,
        ..read.clone()
    };
    let again = crate::graph_pim::sync(&c, &Pim { tasks: vec![changed], ..Default::default() }, 1_792_000_100).unwrap();
    assert!(again.errors.is_empty(), "{:?}", again.errors);
    let data = server.data.lock().unwrap();
    assert_eq!(data.tasks.iter().filter(|t| t["id"] == "T1").count(), 1);
    assert!(data.tasks.iter().any(|t| t["id"] == "T1" && t["title"] == "Finished" && t["status"] == "completed"));
}

/// A list made here goes to To Do at once, and is said done once it is made.
#[test]
fn a_task_list_made_here_goes_to_to_do() {
    use quatrelle_model::pim::{Pim, TaskListChange};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let pim = Pim { task_list_changes: vec![TaskListChange::Create { name: "Errands".into() }], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.task_list_changes_done, [TaskListChange::Create { name: "Errands".into() }]);
    let data = server.data.lock().unwrap();
    assert_eq!(data.task_lists.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["Tasks", "Errands"]);
    assert!(data.calls.iter().any(|c| c == "POST /me/todo/lists"), "{:?}", data.calls);
}

/// An old sign-in without `Tasks.ReadWrite` says to sign in again, while the calendar and
/// contacts it can already read still come through.
#[test]
fn graph_without_the_tasks_permission_still_syncs_other_pim() {
    let mut d = Data { tasks_forbidden: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.events.push(json!({
        "id": "E1", "calendar": "CAL1", "iCalUId": "e1", "subject": "Appointment",
        "start": {"dateTime": "2026-10-20T09:00:00.0000000"}, "end": {"dateTime": "2026-10-20T10:00:00.0000000"}
    }));
    d.contacts.push(json!({"id": "C1", "displayName": "Ana Lima"}));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &quatrelle_model::pim::Pim::default(), 1_792_000_000).unwrap();
    assert_eq!(sync.events.len(), 1);
    assert_eq!(sync.cards.len(), 1);
    assert!(sync.task_lists.is_none());
    assert!(sync.tasks.is_none());
    assert!(sync.errors.iter().any(|e| e.contains("sign in again") && e.contains("Microsoft To Do")), "{:?}", sync.errors);
}

/// To Do writes happen after the other PIM reads, so a failed calendar read cannot leave a task
/// list or task acknowledged only on the server and posted again on the next pass.
#[test]
fn graph_waits_to_write_tasks_until_other_pim_reads_succeed() {
    use quatrelle_model::pim::{Pim, StoredTask, Task, TaskListChange};
    let mut d = Data { calendars_forbidden: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let pim = Pim {
        tasks: vec![StoredTask {
            list: String::new(),
            task: Task { uid: "local".into(), subject: "Send only once".into(), ..Default::default() },
            dirty: true,
            ..Default::default()
        }],
        task_list_changes: vec![TaskListChange::Create { name: "Later".into() }],
        ..Default::default()
    };
    assert!(crate::graph_pim::sync(&c, &pim, 1_792_000_000).is_err());
    {
        let data = server.data.lock().unwrap();
        assert!(data.tasks.is_empty(), "the task isn't written before calendar discovery");
        assert_eq!(data.task_lists, [("TL1".into(), "Tasks".into())], "the new list isn't lost before its acknowledgement");
    }
    server.data.lock().unwrap().calendars_forbidden = false;
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.task_list_changes_done, [TaskListChange::Create { name: "Later".into() }]);
    assert_eq!(sync.pushed_tasks.len(), 1);
    assert_eq!(server.data.lock().unwrap().tasks.len(), 1);
}

/// A Microsoft account with no mailbox (signed in with a Gmail address) said "Connecting…" for
/// good: each refusal was retried at once. It says why and waits until asked.
#[test]
fn a_microsoft_account_without_a_mailbox_says_so_and_stops() {
    let server = serve(Data { no_mailbox: true, ..Default::default() });
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-nomailbox-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut pool = crate::worker::Pool::new(Store::open(&dir).unwrap(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: "me@gmail.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret(TOKEN.into())) });
    let seen = until(&pool, "the error", |e| matches!(e, Event::Status { status: SyncStatus::Error { .. }, .. }));
    let error = seen.iter().find_map(|e| match e {
        Event::Status { status: SyncStatus::Error { error }, .. } => Some(error.clone()),
        _ => None,
    });
    assert!(error.as_deref().is_some_and(|e| e.contains("no Outlook.com or Microsoft 365 mailbox")), "{error:?}");
    std::thread::sleep(Duration::from_millis(1500));
    let tries = server.data.lock().unwrap().calls.len();
    assert!(tries <= 2, "asked once, not over and over: {tries} requests");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two regressions together. Batched GETs lacked the ImmutableId preference, so their ids
/// didn't match the listing's and a third sync re-downloaded everything; and 429 entries
/// inside a batch were treated as absent. Here the server caps batches at 4 (then 2) and
/// refuses the first request outright.
#[test]
fn graph_batched_details_keep_stable_ids_and_retry_when_busy() {
    let mut d = Data { at_once: Some(4), throttle: 1, ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"));
    for n in 1..=30 {
        let raw = format!("From: Zoe <zoe@studio.example>\r\nTo: me@x.example\r\nSubject: Note {n}\r\nMessage-ID: <n{n}@x>\r\n\r\nHi.\r\n");
        d.deliver(&inbox, raw.as_bytes(), true, &format!("2024-05-{:02}T09:00:00Z", n % 28 + 1));
    }
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-batches-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::default();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    let opts = crate::sync::SyncOptions { window: 1000, prefetch: 0, ..Default::default() };
    let first = crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    assert_eq!((first.new, store.load_folder("a1", "INBOX").unwrap().messages.len()), (30, 30), "all 30 arrived");
    // Ten more: below the threshold, so they're fetched individually through $batch.
    {
        let mut d = server.data.lock().unwrap();
        let inbox = d.resolve("inbox").unwrap();
        for n in 31..=40 {
            let raw = format!("From: Zoe <zoe@studio.example>\r\nTo: me@x.example\r\nSubject: Note {n}\r\nMessage-ID: <n{n}@x>\r\n\r\nHi.\r\n");
            d.deliver(&inbox, raw.as_bytes(), true, "2024-06-01T09:00:00Z");
        }
        d.at_once = Some(2);
    }
    let more = crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    assert_eq!((more.new, store.load_folder("a1", "INBOX").unwrap().messages.len()), (10, 40));
    assert!(server.data.lock().unwrap().calls.iter().any(|c| c.starts_with("POST /$batch")), "used $batch");
    server.data.lock().unwrap().calls.clear();
    let again = crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let calls = server.data.lock().unwrap().calls.clone();
    assert_eq!((again.new, again.removed), (0, 0), "{calls:?}");
    assert!(!calls.iter().any(|c| c.contains("/me/messages/")), "no per-message GETs on a quiet sync: {calls:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Graph files a sent message's copy a moment after taking it: Sent Items showed it only at the
/// next poll (minutes) or Send / Receive. It's read again soon after.
#[test]
fn voting_buttons_come_in_and_a_vote_goes_back_through_graph() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.folder("Drafts", None, Some("drafts"));
    let sent = d.folder("Sent Items", None, Some("sentitems"));
    let lunch = d.deliver(&inbox, &mail("Team lunch on Friday?", "v1"), false, "2024-05-06T09:00:00Z");
    d.messages.iter_mut().find(|m| m.id == lunch).unwrap().voting = quatrelle_model::voting::stream(&["Oui", "Non"]);
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-vote-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret(TOKEN.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let m = store.load_folder("a1", "INBOX").unwrap().messages.into_iter().find(|m| m.subject == "Team lunch on Friday?").unwrap();
    assert_eq!(m.voting, ["Oui", "Non"]);
    pool.submit(Job::Vote { key: m.key.clone(), choice: "Non".into() });
    let seen = until(&pool, "voted", |e| matches!(e, Event::Voted { .. }));
    assert!(matches!(seen.last(), Some(Event::Voted { error: None, .. })), "{seen:?}");
    let d = data.lock().unwrap();
    assert_eq!(d.votes, [("Non: Team lunch on Friday?".to_string(), "Non".to_string())]);
    let reply = d.messages.iter().find(|m| m.folder == sent).unwrap();
    assert!(String::from_utf8_lossy(&reply.raw).contains("In-Reply-To: <v1@x>"), "made as a reply");
    drop(d);
    assert_eq!(store.load_folder("a1", "INBOX").unwrap().find(m.key.uid).unwrap().voted, "Non");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_shared_mailbox_opens_under_the_account_and_keeps_its_mail() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.folder("Deleted Items", None, Some("deleteditems"));
    d.deliver(&inbox, &mail("Mine", "o1"), true, "2024-05-06T09:00:00Z");
    let support = "support@contoso.example";
    d.shared = vec![support.into()];
    let their_inbox = d.shared_folder(support, "Inbox", None, Some("inbox"));
    let their_trash = d.shared_folder(support, "Deleted Items", None, Some("deleteditems"));
    d.shared_folder(support, "Escalated", Some(&their_inbox), None);
    let ticket = d.deliver(&their_inbox, &mail("Printer on fire", "s1"), false, "2024-05-06T10:00:00Z");
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-shared-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    // A mailbox this account may not open is left out; the rest still lists.
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@contoso.example".into(),
        graph: Some(server.base.clone()),
        shared_mailboxes: vec![support.into(), "boss@contoso.example".into()],
        ..Default::default()
    };
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret(TOKEN.into())) });
    let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let folders = seen.iter().rev().find_map(|e| match e {
        Event::Folders { folders, .. } => Some(folders.clone()),
        _ => None,
    });
    let paths: Vec<String> = folders.unwrap().iter().map(|f| f.path.clone()).collect();
    for want in
        ["INBOX", support, "support@contoso.example/Inbox", "support@contoso.example/Inbox/Escalated", "support@contoso.example/Deleted Items"]
    {
        assert!(paths.iter().any(|p| p == want), "{want} in {paths:?}");
    }
    assert!(!paths.iter().any(|p| p.starts_with("boss@")));
    // Its mail syncs, through its own address.
    eventually("their inbox", || store.load_folder("a1", "support@contoso.example/Inbox").is_ok_and(|f| f.messages.len() == 1));
    let key = store.load_folder("a1", "support@contoso.example/Inbox").unwrap().messages[0].key.clone();
    pool.submit(Job::FetchBody { key: key.clone() });
    until(&pool, "their message", |e| matches!(e, Event::Body { key: k, .. } if *k == key));
    // Read there, and deleted to its own Deleted Items.
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on: true, all: false } });
    eventually("read in their mailbox", || data.lock().unwrap().message(&ticket).is_some_and(|m| m.read));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "support@contoso.example/Deleted Items".into() } });
    eventually("in their Deleted Items", || data.lock().unwrap().message(&ticket).is_some_and(|m| m.folder == their_trash));
    // Mine moved into their Inbox: refused (no copy Graph files there is the message), it stays
    // in mine, said in Quatrelle's words.
    let mine = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![mine], to: "support@contoso.example/Inbox".into() } });
    let seen = until(&pool, "the move refused", |e| matches!(e, Event::OpFailed { .. }));
    assert!(
        matches!(seen.last(), Some(Event::OpFailed { error, .. }) if error.contains(quatrelle_model::job::GRAPH_MOVE_BETWEEN_REFUSED)),
        "{seen:?}"
    );
    let d = data.lock().unwrap();
    let mine = |m: &&Msg| quatrelle_mime::parse(&m.raw).is_some_and(|p| p.subject == "Mine");
    let held: Vec<&str> = d.messages.iter().filter(mine).map(|m| m.folder.as_str()).collect();
    assert_eq!(held, [inbox.as_str()], "in mine, and only there");
    drop(d);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn calendar_groups_come_in_as_outlook_keeps_them() {
    use quatrelle_model::pim::Pim;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.calendars.push(("CAL2".into(), "Birthdays".into()));
    // My Calendars holds the account's own; a team's holds a colleague's, shared with it.
    d.groups.push(("G1".into(), "My Calendars".into(), vec!["CAL1".into(), "CAL2".into()]));
    d.groups.push(("G2".into(), "Team: Stéphane".into(), vec!["SC1".into()]));
    d.group_calendars.push(("SC1".into(), "Calendar".into(), "Emilien".into(), false));
    d.events.push(json!({"id": "E9", "calendar": "SC1", "iCalUId": "plan", "subject": "Planning",
        "start": {"dateTime": "2026-10-19T09:30:00.0000000"}, "end": {"dateTime": "2026-10-19T10:30:00.0000000"}}));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let cals = sync.calendars.unwrap();
    let own = cals.iter().find(|x| x.id == "CAL1").unwrap();
    assert_eq!((own.group.as_str(), own.read_only), ("", false), "My Calendars is the account's own");
    let theirs = cals.iter().find(|x| x.id == "SC1").unwrap();
    assert_eq!((theirs.name.as_str(), theirs.group.as_str(), theirs.read_only), ("Emilien", "Team: Stéphane", true));
    assert!(sync.events.iter().any(|e| e.calendar == "SC1" && e.event.summary == "Planning"), "its events, read inside its group");
    assert!(sync.synced_calendars.contains(&"SC1".to_string()));
}

#[test]
fn a_sent_message_shows_in_sent_items_soon_after() {
    let mut d = Data { file_late: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"));
    d.folder("Sent Items", None, Some("sentitems"));
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-sentsoon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret(TOKEN.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::Send {
        account: "a1".into(),
        id: 1,
        raw: mail("Poster", "s1"),
        from: "me@contoso.example".into(),
        recipients: vec!["zoe@contoso.example".into()],
        sent_folder: Some("Sent Items".into()),
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { .. }));
    eventually("the copy in Sent Items", || store.load_folder("a1", "Sent Items").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Poster")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_exchange_account_syncs_changes_and_sends_through_graph() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.folder("Drafts", None, Some("drafts"));
    let sent = d.folder("Sent Items", None, Some("sentitems"));
    let trash = d.folder("Deleted Items", None, Some("deleteditems"));
    d.folder("Outbox", None, Some("outbox"));
    let projects = d.folder("Projects", None, None);
    d.folder("2024", Some(&projects), None);
    d.replies = json!({"status": "disabled", "internalReplyMessage": ""});
    let first = d.deliver(&inbox, &mail("Storyboard", "m1"), true, "2024-05-06T09:00:00Z");
    let second = d.deliver(&inbox, &mail("Sound mix", "m2"), false, "2024-05-06T10:00:00Z");
    d.deliver(&projects, &mail("Plan", "m3"), true, "2024-05-01T10:00:00Z");
    let server = serve(d);
    let data = server.data.clone();

    let dir = std::env::temp_dir().join(format!("quatrelle-graph-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        name: "Me".into(),
        email: "me@contoso.example".into(),
        username: "me@contoso.example".into(),
        graph: Some(server.base.clone()),
        ..Default::default()
    };
    assert!(!account.is_local() && account.is_api());

    // A token Microsoft refuses means signing in again.
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret("expired".into())) });
    until(&pool, "sign in again", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));

    pool.submit(Job::Start { account: account.clone(), password: Some(Secret(TOKEN.into())) });
    let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let folders = seen
        .iter()
        .rev()
        .find_map(|e| match e {
            Event::Folders { folders, .. } => Some(folders.clone()),
            _ => None,
        })
        .unwrap();
    let mut paths: Vec<&str> = folders.iter().map(|f| f.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        ["Deleted Items", "Drafts", "INBOX", "Projects", "Projects/2024", "Sent Items"],
        "pages followed, children listed, the Outbox left out"
    );
    let role = |p: &str| folders.iter().find(|f| f.path == p).unwrap().role;
    assert_eq!((role("Sent Items"), role("Deleted Items")), (quatrelle_model::FolderRole::Sent, quatrelle_model::FolderRole::Trash));
    let inbox_folder = folders.iter().find(|f| f.path == "INBOX").unwrap();
    assert_eq!((inbox_folder.total, inbox_folder.unread), (2, 1));
    let st = store.load_folder("a1", "INBOX").unwrap();
    let subjects: Vec<&str> = st.messages.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, ["Sound mix", "Storyboard"], "newest first");
    assert!(st.messages[1].flags.seen && !st.messages[0].flags.seen);
    assert_eq!(st.messages[0].from.email, "zoe@contoso.example");
    assert!(store.has_body(&st.messages[0].key), "the newest sources are downloaded");

    // Open a message whose source isn't cached.
    let key = st.messages[0].key.clone();
    store.remove_body(&key);
    pool.submit(Job::FetchBody { key: key.clone() });
    until(&pool, "body", |e| matches!(e, Event::Body { key: k, raw } if *k == key && raw.starts_with(b"From:")));

    // Read, flag, move: the same message keeps its number.
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on: true, all: false } });
    eventually("read on the server", || data.lock().unwrap().message(&second).unwrap().read);
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Flagged, on: true, all: false } });
    eventually("flagged on the server", || data.lock().unwrap().message(&second).unwrap().flagged);
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key.clone()], to: "Projects".into() } });
    eventually("moved on the server", || data.lock().unwrap().message(&second).unwrap().folder == projects);
    until(
        &pool,
        "the move shows in Projects",
        |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Projects"),
    );
    assert!(
        store.load_folder("a1", "Projects").unwrap().messages.iter().any(|m| m.subject == "Sound mix" && m.key.uid == key.uid && m.flags.flagged)
    );

    // Folders: create inside Projects, rename and move it to the top, delete it.
    pool.submit(Job::Apply { account: "a1".into(), op: Op::CreateFolder { path: "Projects/Caf&AOk-".into() } });
    eventually("created", || data.lock().unwrap().by_name("Café").is_some_and(|f| f.parent == projects));
    until(&pool, "folder list", |e| matches!(e, Event::Folders { folders, .. } if folders.iter().any(|f| f.path == "Projects/Caf&AOk-")));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::RenameFolder { from: "Projects/Caf&AOk-".into(), to: "Clients".into() } });
    eventually("renamed", || data.lock().unwrap().by_name("Clients").is_some_and(|f| f.parent == ROOT));
    until(&pool, "renamed in the list", |e| matches!(e, Event::Folders { folders, .. } if folders.iter().any(|f| f.path == "Clients")));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::DeleteFolder { path: "Clients".into() } });
    eventually("deleted", || data.lock().unwrap().by_name("Clients").is_none());

    // Automatic replies.
    pool.submit(Job::GetVacation { account: "a1".into() });
    until(&pool, "replies read", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if !v.enabled));
    let away = quatrelle_model::job::Vacation {
        enabled: true,
        subject: String::new(),
        text: "Back on Monday".into(),
        from: Some("2026-10-15".into()),
        until: Some("2026-10-20".into()),
        starts: Some("2026-10-15T00:00:00Z".into()),
        ends: Some("2026-10-20T23:59:59Z".into()),
        external: Some("Out of office".into()),
        outside: "none".into(),
        ..Default::default()
    };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: away.clone() });
    until(&pool, "replies on", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if *v == away));
    assert_eq!(data.lock().unwrap().replies["scheduledEndDateTime"]["dateTime"], "2026-10-20T23:59:59");
    // Replies written in the rich editor go as the HTML given, and come back as it.
    let rich = quatrelle_model::job::Vacation {
        text: "Back Monday".into(),
        html: Some("<div><b>Back</b> Monday</div>".into()),
        external: Some("Out".into()),
        external_html: Some("<div><i>Out</i></div>".into()),
        outside: "all".into(),
        ..away.clone()
    };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: rich.clone() });
    until(
        &pool,
        "formatted replies",
        |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if v.html == rich.html && v.external_html == rich.external_html && v.formatted),
    );
    let r = data.lock().unwrap().replies.clone();
    assert_eq!(
        (r["internalReplyMessage"].as_str(), r["externalReplyMessage"].as_str()),
        (Some("<div><b>Back</b> Monday</div>"), Some("<div><i>Out</i></div>"))
    );
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: away.clone() });
    until(&pool, "plain again", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if *v == away));
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: quatrelle_model::job::Vacation { text: "refuse".into(), ..away.clone() } });
    until(&pool, "a refused change", |e| matches!(e, Event::Vacation { vacation: Some(v), error: Some(_), .. } if *v == away));

    // Empty Deleted Items; delete for good.
    for i in 0..3 {
        data.lock().unwrap().deliver(&trash, &mail(&format!("Old {i}"), &format!("t{i}")), true, "2024-01-01T00:00:00Z");
    }
    pool.submit(Job::Apply { account: "a1".into(), op: Op::EmptyFolder { path: "Deleted Items".into() } });
    eventually("emptied", || !data.lock().unwrap().messages.iter().any(|m| m.folder == trash));
    let gone = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Storyboard").unwrap().key.clone();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Expunge { keys: vec![gone], tidy: false } });
    eventually("deleted for good", || data.lock().unwrap().message(&first).is_none());

    // Send: the Bcc goes in the MIME for Exchange; Sent Items has the copy.
    let raw = b"From: me@contoso.example\r\nTo: zoe@contoso.example\r\nSubject: e2e\r\nMessage-ID: <e2e@x>\r\n\r\nhi\r\n".to_vec();
    let send = |id: u64, to: Vec<String>| Job::Send {
        account: "a1".into(),
        id,
        raw: raw.clone(),
        from: "me@contoso.example".into(),
        recipients: to,
        sent_folder: Some("Sent Items".into()),
    };
    pool.submit(send(7, vec!["zoe@contoso.example".into(), "boss@contoso.example".into()]));
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    until(
        &pool,
        "the copy in Sent",
        |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Sent Items"),
    );
    let out = String::from_utf8(data.lock().unwrap().sent.last().unwrap().clone()).unwrap();
    assert!(out.starts_with("Bcc: boss@contoso.example\r\nFrom:"), "{out}");
    assert!(data.lock().unwrap().messages.iter().any(|m| m.folder == sent));
    pool.submit(send(8, vec!["nobody@contoso.example".into()]));
    until(&pool, "refused", |e| matches!(e, Event::SendFailed { id: 8, error, .. } if error.contains("no such recipient")));

    // A draft replaces its earlier copy.
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft one", "d1"), folder: "Drafts".into(), replaces: None });
    until(&pool, "draft", |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Drafts"));
    let draft = store.load_folder("a1", "Drafts").unwrap().messages.iter().find(|m| m.subject == "Draft one").unwrap().key.clone();
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft two", "d2"), folder: "Drafts".into(), replaces: Some(draft) });
    eventually("one draft left", || data.lock().unwrap().messages.iter().filter(|m| m.draft).count() == 1);
    assert!(data.lock().unwrap().calls.iter().any(|c| c.starts_with("POST /$batch")), "small requests go in batches");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(dir);
}

/// A message whose source the server won't give doesn't stop the folder: the others
/// download, and the folder syncs.
#[test]
fn one_unreadable_message_holds_up_nothing() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let mail =
        |s: &str| format!("From: Zoe <zoe@studio.example>\r\nTo: me@x.example\r\nSubject: {s}\r\nMessage-ID: <{s}@x>\r\n\r\nHello.\r\n").into_bytes();
    d.deliver(&inbox, &mail("one"), false, "2026-10-01T09:00:00Z");
    let bad = d.deliver(&inbox, &mail("two"), false, "2026-10-01T10:00:00Z");
    d.deliver(&inbox, &mail("three"), false, "2026-10-01T11:00:00Z");
    d.unreadable.push(bad);
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let store = crate::fake::tests_store("graph-unreadable");
    let mut st = crate::jmap::State::default();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &crate::sync::SyncOptions::default()).unwrap();
    let fs = store.load_folder("a1", "INBOX").unwrap();
    assert_eq!(fs.messages.len(), 3);
    let with_body: Vec<&str> = fs.messages.iter().filter(|m| store.has_body(&m.key)).map(|m| m.subject.as_str()).collect();
    assert_eq!(with_body, ["three", "one"], "the others downloaded");
    let _ = std::fs::remove_dir_all(store.root());
}

/// Rooms come from the Places API (the room lists and their rooms) or, where the sign-in can't
/// use it, from the older `findRoomLists` and `findRooms`; with no lists at all, every room the
/// directory knows. Free/busy comes from `getSchedule`: each schedule's items, or its refusal.
/// A meeting made with a room carries it as a resource attendee, read back as one.
#[test]
fn rooms_and_availability_come_through_graph() {
    use quatrelle_model::ical::{Attendee, CalEvent};
    use quatrelle_model::pim::{Pim, StoredEvent};
    use quatrelle_model::scheduling::BusyKind;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.room_lists = vec![("Lyon".into(), "rooms.lyon@contoso.example".into())];
    d.rooms = vec![
        ("Salle Rhône".into(), "room.rhone@contoso.example".into(), "rooms.lyon@contoso.example".into()),
        ("Salle Seine".into(), "room.seine@contoso.example".into(), "rooms.paris@contoso.example".into()),
    ];
    d.others = vec![("ana@contoso.example".into(), false)];
    let at = |h: u32| json!({"dateTime": format!("2026-10-22T{h:02}:00:00.0000000"), "timeZone": "UTC"});
    d.events.push(json!({"id": "E1", "calendar": "CAL1", "iCalUId": "e1", "subject": "Budget", "start": at(9), "end": at(10)}));
    d.events.push(json!({"id": "A1", "calendar": "user:ana@contoso.example", "iCalUId": "a1", "subject": "Ana's lunch", "start": at(12), "end": at(13), "showAs": "tentative"}));
    d.busy.push(("room.rhone@contoso.example".into(), "2026-10-22T13:00:00".into(), "2026-10-22T14:00:00".into(), "busy".into(), "Dailies".into()));
    d.no_freebusy = vec!["secret@contoso.example".into()];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let (lists, rooms) = crate::graph_pim::scheduling::rooms(&c).unwrap();
    assert_eq!(lists.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Lyon"]);
    assert_eq!(rooms.iter().map(|r| (r.name.as_str(), r.list.as_str())).collect::<Vec<_>>(), [("Salle Rhône", "Lyon")], "the lists' rooms");
    assert!(server.data.lock().unwrap().calls.iter().any(|c| c.starts_with("GET /places/microsoft.graph.roomList")));
    let from = quatrelle_jmap::utc_date("2026-10-22T00:00:00Z").unwrap();
    let emails =
        ["riley@contoso.example".to_string(), "ana@contoso.example".into(), "room.rhone@contoso.example".into(), "secret@contoso.example".into()];
    let out = crate::graph_pim::scheduling::availability(&c, &emails, from, from + 86_400).unwrap();
    let slots = |i: usize| out[i].slots.iter().map(|s| (s.start - from, s.end - from, s.kind, s.subject.clone())).collect::<Vec<_>>();
    assert_eq!(slots(0), [(9 * 3600, 10 * 3600, BusyKind::Busy, "Budget".to_string())]);
    assert_eq!(slots(1), [(12 * 3600, 13 * 3600, BusyKind::Tentative, "Ana's lunch".to_string())]);
    assert_eq!(slots(2), [(13 * 3600, 14 * 3600, BusyKind::Busy, "Dailies".to_string())]);
    assert!(out[3].error.as_deref().is_some_and(|e| e.contains("free/busy")), "{:?}", out[3]);
    let asked = server.data.lock().unwrap().schedule_asked.clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["schedules"].as_array().map(Vec::len), Some(4));
    assert_eq!(asked[0]["startTime"]["dateTime"], "2026-10-22T00:00:00");
    // Without the Places API: the older functions, the same rooms.
    server.data.lock().unwrap().places_refused = true;
    let (lists, rooms) = crate::graph_pim::scheduling::rooms(&c).unwrap();
    assert_eq!((lists.len(), rooms.len()), (1, 1));
    {
        let d = server.data.lock().unwrap();
        assert!(d.calls.iter().any(|c| c == "GET /me/findRoomLists"), "{:?}", d.calls);
        assert!(d.calls.iter().any(|c| c.starts_with("GET /me/findRooms(RoomList=")), "{:?}", d.calls);
    }
    // No lists at all: every room the directory knows.
    server.data.lock().unwrap().room_lists.clear();
    let (lists, rooms) = crate::graph_pim::scheduling::rooms(&c).unwrap();
    assert!(lists.is_empty());
    assert_eq!(rooms.len(), 2);
    // A meeting with a room: the room is a resource attendee, and reads back as one.
    let who =
        |name: &str, email: &str, cutype: &str| Attendee { name: name.into(), email: email.into(), cutype: cutype.into(), ..Default::default() };
    let mut pim = Pim::default();
    pim.events.push(StoredEvent {
        calendar: "CAL1".into(),
        event: CalEvent {
            uid: "new-1".into(),
            summary: "Poster check".into(),
            start: from + 9 * 3600,
            end: from + 10 * 3600,
            attendees: vec![who("Ana", "ana@contoso.example", ""), who("Salle Rhône", "room.rhone@contoso.example", "ROOM")],
            ..Default::default()
        },
        dirty: true,
        ..Default::default()
    });
    let synced = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(synced.errors.is_empty(), "{:?}", synced.errors);
    {
        let d = server.data.lock().unwrap();
        let made = d.events.iter().find(|e| e["subject"] == "Poster check").unwrap();
        let kinds: Vec<&str> = made["attendees"].as_array().unwrap().iter().map(|a| a["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["required", "resource"]);
    }
    let back = synced.events.iter().find(|e| e.event.summary == "Poster check").unwrap();
    assert_eq!(back.event.attendees.iter().map(|a| a.cutype.as_str()).collect::<Vec<_>>(), ["", "RESOURCE"]);
}

/// The Webex id of an event travels as an extended property of Quatrelle's own: written with the
/// event, asked for with the events (`$expand`), and read back.
#[test]
fn an_events_webex_id_round_trips_through_graph() {
    use quatrelle_model::ical::CalEvent;
    use quatrelle_model::pim::{LOCAL, Pim, StoredEvent};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut pim = Pim::default();
    pim.events.push(StoredEvent {
        calendar: LOCAL.into(),
        event: CalEvent {
            uid: "w-1".into(),
            summary: "Review".into(),
            start: 1_792_000_000,
            end: 1_792_003_600,
            webex_id: Some("abc_123".into()),
            ..Default::default()
        },
        dirty: true,
        ..Default::default()
    });
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let d = server.data.lock().unwrap();
    assert!(
        d.calls.iter().any(|c| c.starts_with("GET /me/calendars/CAL1/events") && c.contains("$expand=singleValueExtendedProperties")),
        "{:?}",
        d.calls
    );
    assert!(d.events.iter().any(|e| e["subject"] == "Review" && e["singleValueExtendedProperties"][0]["value"] == "abc_123"));
    let back = sync.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(back.event.webex_id.as_deref(), Some("abc_123"));
}

/// The Talk link of an event travels as a second extended property, asked for in the same `$expand`.
#[test]
fn an_events_talk_link_round_trips_through_graph() {
    use quatrelle_model::ical::CalEvent;
    use quatrelle_model::pim::{LOCAL, Pim, StoredEvent};
    let link = "https://cloud.contoso.example/index.php/call/abc12345";
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut pim = Pim::default();
    for (uid, summary, talk_link) in [("t-1", "Review", Some(link.to_string())), ("t-2", "Plain", None)] {
        pim.events.push(StoredEvent {
            calendar: LOCAL.into(),
            event: CalEvent { uid: uid.into(), summary: summary.into(), start: 1_792_000_000, end: 1_792_003_600, talk_link, ..Default::default() },
            dirty: true,
            ..Default::default()
        });
    }
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let d = server.data.lock().unwrap();
    assert!(d.calls.iter().any(|c| c.starts_with("GET /me/calendars/CAL1/events") && c.contains("Name%20TalkLink")), "{:?}", d.calls);
    assert!(d.events.iter().any(|e| e["subject"] == "Review" && e["singleValueExtendedProperties"][0]["value"] == link));
    assert!(d.events.iter().any(|e| e["subject"] == "Plain" && e.get("singleValueExtendedProperties").is_none_or(|v| v.is_null())));
    let back = sync.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(back.event.talk_link.as_deref(), Some(link));
    assert_eq!(sync.events.iter().find(|e| e.event.summary == "Plain").unwrap().event.talk_link, None);
}

/// Issue #330: replies Outlook scheduled from Friday 14:00 (in the mailbox's zone, as Graph gives
/// them when asked) to Monday 08:30 UTC, formatted, are saved back as they were when only their
/// state changes; they became whole days, in plain text.
#[test]
fn automatic_replies_keep_their_times_and_formatting_when_saved() {
    use quatrelle_model::job::Vacation;
    let html = "<html><body><p><b>Away</b> until <a href=\"https://example.org\">Monday</a></p></body></html>";
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.replies = json!({
        "status": "scheduled",
        "externalAudience": "all",
        "internalReplyMessage": html,
        "externalReplyMessage": html,
        "scheduledStartDateTime": {"dateTime": "2026-12-04T14:00:00.0000000", "timeZone": "W. Europe Standard Time"},
        "scheduledEndDateTime": {"dateTime": "2026-12-07T08:30:00.0000000", "timeZone": "UTC"},
    });
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = c.vacation().unwrap();
    assert_eq!((read.starts.as_deref(), read.ends.as_deref()), (Some("2026-12-04T13:00:00Z"), Some("2026-12-07T08:30:00Z")));
    assert!(read.formatted, "{read:?}");
    c.set_vacation(&read).unwrap();
    let r = server.data.lock().unwrap().replies.clone();
    assert_eq!(r["scheduledStartDateTime"], json!({"dateTime": "2026-12-04T13:00:00", "timeZone": "UTC"}));
    assert_eq!(r["scheduledEndDateTime"], json!({"dateTime": "2026-12-07T08:30:00", "timeZone": "UTC"}));
    assert_eq!((r["internalReplyMessage"].as_str(), r["externalReplyMessage"].as_str()), (Some(html), Some(html)), "the formatting kept");
    // No one outside answered: the reply for outside is left as it was.
    c.set_vacation(&Vacation { outside: "none".into(), text: "Back on Tuesday".into(), html: None, ..read }).unwrap();
    let r = server.data.lock().unwrap().replies.clone();
    assert_eq!(r["internalReplyMessage"], "Back on Tuesday", "changed: written as its text");
    assert_eq!(r["externalReplyMessage"], html, "outside's, left as it was");
}

/// A task changed here that was deleted on To Do meanwhile (the web, a phone) is gone, not an
/// error repeated at every sync: the PATCH's 404 says so, and a conflict copy is kept.
#[test]
fn a_task_gone_on_the_server_is_gone_not_an_error() {
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let changed = StoredTask {
        href: "graph-task:TL1/T-GONE".into(),
        etag: "e1".into(),
        list: String::new(),
        task: Task { uid: "gone-1".into(), subject: "Deleted elsewhere".into(), ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    let sync = crate::graph_pim::sync(&c, &Pim { tasks: vec![changed], ..Default::default() }, 1_792_000_000).unwrap();
    assert_eq!(sync.gone_tasks, ["graph-task:TL1/T-GONE"], "the PATCH's 404 says the task is gone");
    assert!(sync.errors.is_empty(), "no error to repeat at every sync: {:?}", sync.errors);
    assert!(server.data.lock().unwrap().calls.iter().any(|c| c.starts_with("PATCH /me/todo/lists/TL1/tasks/T-GONE")));
}

/// A change to task lists the server refuses for good (a 403, a list that isn't a To Do one) is
/// said once and leaves the queue: it isn't asked again at every sync, and a refused deletion
/// doesn't keep its list hidden here for ever.
#[test]
fn a_refused_list_change_is_said_once_and_leaves_the_queue() {
    use quatrelle_model::pim::{Pim, TaskListChange};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.task_lists.push(("TL2".into(), "Errands".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    d.forbid.push("PATCH /me/todo/lists/TL2".into());
    d.forbid.push("DELETE /me/todo/lists/TL9".into());
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let changes = vec![
        TaskListChange::Rename { list: "graph:todo:TL2".into(), name: "New name".into() },
        TaskListChange::Rename { list: "ews:tasks:F1".into(), name: "Not To Do".into() },
        TaskListChange::Delete { list: "graph:todo:TL9".into() },
    ];
    let pim = Pim { task_list_changes: changes.clone(), ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert_eq!(sync.task_list_changes_done, changes, "refused for good: done, not asked again at every sync");
    assert_eq!(sync.errors.len(), 3, "each refusal said once: {:?}", sync.errors);
    assert!(sync.errors.iter().any(|e| e.contains("HTTP 403")), "{:?}", sync.errors);
    assert!(sync.errors.iter().any(|e| e.contains("not a Microsoft To Do list")), "{:?}", sync.errors);
}

/// A task moved here to another of the account's To Do lists is moved on the server: made in the
/// new list, then deleted from the old one — and a DELETE the server refuses leaves it in both,
/// said so, never lost.
#[test]
fn a_task_moved_to_another_to_do_list_moves_on_the_server() {
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let moved = |d: &mut Data| {
        d.folder("Inbox", None, Some("inbox"));
        d.task_lists.push(("TL1".into(), "Tasks".into()));
        d.task_lists.push(("TL2".into(), "Groceries".into()));
        d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
        d.tasks.push(json!({"id": "T9", "list": "TL1", "title": "Milk", "status": "notStarted", "importance": "normal"}));
    };
    let pim_of = || Pim {
        tasks: vec![StoredTask {
            href: "graph-task:TL1/T9".into(),
            etag: "e1".into(),
            list: "graph:todo:TL2".into(),
            task: Task { uid: "moved-1".into(), subject: "Milk".into(), ..Default::default() },
            dirty: true,
            ..Default::default()
        }],
        task_moves: [("graph-task:TL1/T9".to_string(), String::new())].into_iter().collect(),
        ..Default::default()
    };

    // The move goes through: the task is in the new list only, and its item here follows.
    let mut d = Data::default();
    moved(&mut d);
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &pim_of(), 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.pushed_tasks.len(), 1);
    assert!(sync.pushed_tasks[0].href.starts_with("graph-task:TL2/"), "its item follows the new list: {}", sync.pushed_tasks[0].href);
    assert_eq!(sync.pushed_tasks[0].list, "graph:todo:TL2");
    {
        let data = server.data.lock().unwrap();
        assert!(data.tasks.iter().any(|t| t["list"] == "TL2" && t["title"] == "Milk"), "made in the new list");
        assert!(!data.tasks.iter().any(|t| t["list"] == "TL1" && t["id"] == "T9"), "deleted from the old one");
        assert!(data.calls.iter().any(|c| c.starts_with("POST /me/todo/lists/TL2/tasks")));
        assert!(data.calls.iter().any(|c| c.starts_with("DELETE /me/todo/lists/TL1/tasks/T9")));
    }
    assert!(sync.tasks.as_ref().unwrap().iter().any(|t| t.list == "graph:todo:TL2" && t.task.subject == "Milk"), "read back in the new list");

    // The DELETE is refused: the task stays in both lists on the server, said so.
    let mut d = Data::default();
    moved(&mut d);
    d.forbid.push("DELETE /me/todo/lists/TL1/tasks/T9".into());
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &pim_of(), 1_792_000_000).unwrap();
    assert_eq!(sync.pushed_tasks.len(), 1, "the POST went through");
    assert!(sync.pushed_tasks[0].href.starts_with("graph-task:TL2/"));
    assert!(sync.errors.iter().any(|e| e.contains("kept in") && e.contains("TL1")), "said: kept in both: {:?}", sync.errors);
    let data = server.data.lock().unwrap();
    assert!(data.tasks.iter().any(|t| t["list"] == "TL2" && t["title"] == "Milk"), "in the new list");
    assert!(data.tasks.iter().any(|t| t["list"] == "TL1" && t["id"] == "T9"), "kept in the old one too, never lost");
}

/// Without a default list (deleted, or never made), no task is POSTed to
/// `/me/todo/lists//tasks`: the want of one is said once instead.
#[test]
fn without_a_default_list_no_task_is_posted_to_an_empty_list() {
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into())); // no well-known list: no defaultList
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let local = StoredTask {
        list: String::new(),
        task: Task { uid: "local-1".into(), subject: "Typed here".into(), ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    let sync = crate::graph_pim::sync(&c, &Pim { tasks: vec![local], ..Default::default() }, 1_792_000_000).unwrap();
    assert_eq!(sync.errors.len(), 1, "{:?}", sync.errors);
    assert!(sync.errors[0].contains("no default list"), "{:?}", sync.errors);
    assert!(
        !server.data.lock().unwrap().calls.iter().any(|c| c.contains("/me/todo/lists//tasks")),
        "no POST to an empty list: {:?}",
        server.data.lock().unwrap().calls
    );
}

/// What To Do listings are asked with (`?$top=100`, so a server that pages by ten doesn't cap
/// the read at the page count's worth), a list not owned by the account (`isOwner: false`) comes
/// as foreign with its name on one line, and a task whose id is past the bound is dropped.
#[test]
fn to_do_listings_ask_for_a_page_size_and_foreign_lists_and_long_ids_are_handled() {
    use quatrelle_model::pim::Pim;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.task_lists.push(("TL2".into(), "Shared\nlist".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    d.not_owned.push("TL2".into());
    d.tasks.push(json!({"id": "x".repeat(600), "list": "TL1", "title": "Huge id", "status": "notStarted", "importance": "normal"}));
    d.tasks.push(json!({"id": "T1", "list": "TL1", "title": "Kept", "status": "notStarted", "importance": "normal"}));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let calls = &server.data.lock().unwrap().calls;
    assert!(calls.iter().any(|c| c == "GET /me/todo/lists?$top=100"), "the lists asked with a page size: {calls:?}");
    assert!(calls.iter().any(|c| c == "GET /me/todo/lists/TL1/tasks?$top=100"), "the tasks too: {calls:?}");
    // The shared list is foreign, its name on one line.
    let lists = serde_json::to_value(&sync.task_lists).unwrap();
    let shared = lists.as_array().unwrap().iter().find(|l| l["id"] == "graph:todo:TL2").unwrap();
    assert_eq!(shared["foreign"], true, "{lists}");
    assert_eq!(shared["name"], "Shared list", "the name cleaned: {lists}");
    // The task with an over-long id is dropped, the other read.
    let tasks = sync.tasks.as_ref().unwrap();
    assert!(tasks.iter().all(|t| t.task.subject != "Huge id"), "an id past the bound names nothing");
    assert!(tasks.iter().any(|t| t.task.subject == "Kept"));
}
