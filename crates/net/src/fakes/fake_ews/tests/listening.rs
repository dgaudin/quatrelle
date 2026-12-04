// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Exchange telling of changes as they happen, through the worker.

use super::*;
use crate::fakes::fake_ews::server::Server;

fn start(server: &Server, store: &Store) -> crate::worker::Pool {
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret(PASSWORD.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool
}

fn count(server: &Server, op: &str) -> usize {
    server.data.lock().unwrap().calls.iter().filter(|c| c.as_str() == op).count()
}

/// As Outlook's Cached Exchange Mode is told of changes: new mail in the Inbox, mail a server
/// rule filed in another folder, a message read elsewhere and a shared mailbox's new mail are
/// read as the server tells of them — the other folders aren't looked at but at the full sync,
/// a quarter of an hour on. The answer the server ends is asked for again (of the server the
/// subscription lives on), and a subscription it forgot is made again: nothing is missed.
#[test]
fn changes_are_read_as_the_server_tells_of_them() {
    let mut d = Data { streaming: true, ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let projects = d.folder("Projects", None, None, "IPF.Note");
    let before = d.deliver(&inbox, &mail("Before", "b1"), false, "2026-10-20T08:00:00Z");
    let team =
        d.shared_mailbox(SharedBox { address: "team@contoso.example".into(), name: "Team".into(), automap: true, legacy: false, granted: true });
    let server = serve(d);
    let store = crate::fake::tests_store("ews-listening");
    let pool = start(&server, &store);
    let subjects =
        |path: &str| store.load_folder("a1", path).map(|f| f.messages.iter().map(|m| m.subject.clone()).collect::<Vec<_>>()).unwrap_or_default();
    let has = |path: &str, subject: &str| subjects(path).iter().any(|s| s == subject);
    eventually("listening", || count(&server, "GetStreamingEvents") >= 2);
    let deliver = |folder: &str, subject: &str, id: &str| {
        server.data.lock().unwrap().deliver(folder, &mail(subject, id), false, "2026-10-24T08:00:00Z");
    };
    deliver(&inbox, "Just now", "n1");
    deliver(&projects, "Filed by a rule", "n2");
    deliver(&team, "For the team", "n3");
    eventually("the new mail, wherever it came", || {
        has("INBOX", "Just now") && has("Projects", "Filed by a rule") && has("Team/Inbox", "For the team")
    });
    // Read elsewhere: the mark comes too.
    server.data.lock().unwrap().items.iter_mut().filter(|i| i.id == before).for_each(|i| i.read = true);
    let seen = || store.load_folder("a1", "INBOX").unwrap().messages.iter().any(|m| m.subject == "Before" && m.flags.seen);
    eventually("the read mark", seen);
    // The server ends each answer (every couple of seconds here): asked for again.
    let streams = count(&server, "GetStreamingEvents");
    eventually("asked again", || count(&server, "GetStreamingEvents") >= streams + 2);
    deliver(&inbox, "After a while", "n4");
    eventually("still told", || has("INBOX", "After a while"));
    let cookies = server.data.lock().unwrap().stream_cookies.clone();
    assert!(cookies.iter().all(|c| c == crate::fakes::fake_ews::streaming::BACKEND), "asked of the server the subscription lives on: {cookies:?}");
    // The server forgot the subscriptions (it was restarted): made again, and what came
    // meanwhile read.
    let subscribed = count(&server, "Subscribe");
    {
        let mut d = server.data.lock().unwrap();
        d.subscriptions.clear();
        d.deliver(&inbox, &mail("While forgotten", "n5"), false, "2026-10-24T08:00:00Z");
    }
    eventually("subscribed again", || count(&server, "Subscribe") > subscribed);
    eventually("nothing missed", || has("INBOX", "While forgotten"));
    deliver(&projects, "Filed again", "n6");
    eventually("told again", || has("Projects", "Filed again"));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server that can't tell of changes (older than Exchange 2010 SP1): asked once, then the
/// Inbox is looked at as before.
#[test]
fn a_server_that_cant_tell_is_looked_at_as_before() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Before", "b1"), false, "2026-10-20T08:00:00Z");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-not-listening");
    let mut pool = start(&server, &store);
    eventually("asked", || count(&server, "Subscribe") == 1);
    pool.submit(Job::SyncAll { account: "a1".into() });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((count(&server, "Subscribe"), count(&server, "GetStreamingEvents")), (1, 0), "asked once, never listened");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A meeting accepted on the phone, or one a colleague who may moved: the calendar is read as
/// the server tells of it, not at the next full sync a quarter of an hour on.
#[test]
fn the_calendar_is_read_as_the_server_tells_of_its_changes() {
    let mut d = Data { streaming: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-listening-calendar");
    let pool = start(&server, &store);
    eventually("listening", || count(&server, "GetStreamingEvents") >= 2);
    until(&pool, "the full sync's own read of the calendar", |e| matches!(e, Event::DavSynced { .. }));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (start, end) = (crate::ews_pim::utc(now + 86_400), crate::ews_pim::utc(now + 90_000));
    let it = parse(&format!(
        "<t:CalendarItem><t:Subject>Budget review</t:Subject><t:Start>{start}</t:Start><t:End>{end}</t:End>\
         <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>budget-1</t:UID></t:CalendarItem>"
    ));
    server.data.lock().unwrap().pim.push(("N1".into(), cal, it.kids[0].clone()));
    until(&pool, "the new meeting", |e| matches!(e, Event::DavSynced { sync, .. } if sync.events.iter().any(|x| x.event.summary == "Budget review")));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A task made in Outlook is read as the server tells of it, as a meeting is: it showed only at
/// the next full sync, a quarter of an hour on (27/10). The Tasks folder alone, at once: the
/// calendars' and contacts' sync runs once a minute at most, and a task made just after one
/// waited for the next (28/10).
#[test]
fn a_task_is_read_as_the_server_tells_of_it() {
    let mut d = Data { streaming: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let tasks = d.folder("Tasks", None, Some("tasks"), "IPF.Task");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-listening-tasks");
    let pool = start(&server, &store);
    eventually("listening", || count(&server, "GetStreamingEvents") >= 2);
    until(&pool, "the full sync's own read of the tasks", |e| matches!(e, Event::DavSynced { .. }));
    let it = parse(
        "<t:Task><t:ItemClass>IPM.Task</t:ItemClass><t:Subject>Rappeler le client</t:Subject><t:Status>NotStarted</t:Status>\
         <t:PercentComplete>0</t:PercentComplete></t:Task>",
    );
    server.data.lock().unwrap().pim.push(("T9".into(), tasks, it.kids[0].clone()));
    until(&pool, "the new task, the calendar not read again", |e| {
        matches!(e, Event::DavSynced { sync, .. }
                if sync.calendars.is_none() && sync.tasks.as_ref().is_some_and(|t| t.iter().any(|x| x.task.subject == "Rappeler le client")))
    });
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// New mail shows as soon as its header is in, as Outlook shows it: the list is told of before
/// the message is downloaded whole (a megabyte or two took as long again).
#[test]
fn new_mail_shows_before_it_is_downloaded_whole() {
    let mut d = Data { streaming: true, ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-listening-shown");
    let pool = start(&server, &store);
    eventually("listening", || count(&server, "GetStreamingEvents") >= 1);
    server.data.lock().unwrap().slow_sources = Some(Duration::from_secs(3));
    server.data.lock().unwrap().deliver(&inbox, &mail("Just now", "n1"), false, "2026-10-24T08:00:00Z");
    let new = || store.load_folder("a1", "INBOX").ok().and_then(|f| f.messages.iter().find(|m| m.subject == "Just now").map(|m| m.key.clone()));
    until(&pool, "the new mail in the list", |e| {
        matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "INBOX") && new().is_some()
    });
    let key = new().unwrap();
    assert!(!store.has_body(&key), "shown before its source came");
    eventually("then downloaded whole", || store.has_body(&key));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The full sync every quarter of an hour reads a hundred folders: what the server tells of
/// meanwhile is read between two of them, not once the pass is done.
#[test]
fn new_mail_is_read_during_a_full_sync() {
    let mut d = Data { streaming: true, ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    for n in 1..=5 {
        d.folder(&format!("F{n}"), None, None, "IPF.Note");
    }
    let server = serve(d);
    let store = crate::fake::tests_store("ews-listening-pass");
    let mut pool = start(&server, &store);
    eventually("listening", || count(&server, "GetStreamingEvents") >= 1);
    server.data.lock().unwrap().slow_counts = Some(Duration::from_millis(300));
    pool.submit(Job::SyncAll { account: "a1".into() });
    let syncing = |e: &Event, f: &str| matches!(e, Event::Status { status: SyncStatus::Syncing { folder }, .. } if folder == f);
    until(&pool, "the pass under way", |e| syncing(e, "F2"));
    server.data.lock().unwrap().deliver(&inbox, &mail("During the pass", "n1"), false, "2026-10-24T08:00:00Z");
    let seen = until(&pool, "the pass's last folder", |e| syncing(e, "F5"));
    assert!(seen.iter().any(|e| syncing(e, "INBOX")), "the Inbox read during the pass: {seen:?}");
    let has = || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "During the pass"));
    eventually("the new mail", has);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// An answer of notifications whose status and headers come only with the first thing it tells
/// (EWS doesn't say when they come): the account stops at once when asked to, and is told of new
/// mail as before. Its connection waited for them for up to a minute, deaf to the stop: the CLI
/// gave up on it after 30 s at the end of each `send`.
#[test]
fn an_answer_whose_head_comes_late_is_heard_and_stopped_at_once() {
    let mut d = Data { streaming: true, stream_head_held: true, stream_for: Duration::from_secs(40), ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Before", "b1"), false, "2026-10-20T08:00:00Z");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-head-held");
    // Stopped while the server keeps the head.
    let pool = start(&server, &store);
    eventually("listening", || count(&server, "GetStreamingEvents") >= 1);
    std::thread::sleep(Duration::from_millis(300));
    let asked = std::time::Instant::now();
    assert!(pool.shutdown_within(Duration::from_secs(10)), "stopped while the server keeps its answer's head");
    assert!(asked.elapsed() < Duration::from_secs(5), "at once: {:?}", asked.elapsed());
    // Told of new mail with the head.
    let pool = start(&server, &store);
    eventually("listening again", || count(&server, "GetStreamingEvents") >= 2);
    server.data.lock().unwrap().deliver(&inbox, &mail("Told late", "t1"), false, "2026-10-20T09:00:00Z");
    eventually("read as it was told", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.len() == 2));
    assert!(pool.shutdown_within(Duration::from_secs(10)));
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server that sends nothing of an answer of notifications until it ends (grommunio, behind its
/// proxy: all at once at the end) would keep a new mail waiting as long as an answer lasts, ten
/// minutes: once an answer is seen to have held what it told until its end, the next answers are
/// asked for a minute. Exchange's, which tell as things come, keep their ten minutes.
#[test]
fn a_server_that_holds_its_notifications_is_asked_for_short_answers() {
    for grommunio in [false, true] {
        let mut d = Data { streaming: true, stream_for: Duration::from_millis(600), ..Default::default() };
        if grommunio {
            d.grommunio = crate::fakes::fake_ews::Grommunio::all();
        }
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let server = serve(d);
        let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
        let mut ear = c.listen(None, &[]).unwrap();
        let (mut told, mut delivered) = (false, false);
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until && (!told || server.data.lock().unwrap().stream_timeouts.len() < 3) {
            if !ear.heard(&c, Duration::from_millis(50)).unwrap().is_empty() {
                told = true;
            }
            if !delivered && count(&server, "GetStreamingEvents") >= 1 {
                server.data.lock().unwrap().deliver(&inbox, &mail("Just now", "n1"), false, "2026-10-24T08:00:00Z");
                delivered = true;
            }
        }
        assert!(told, "grommunio {grommunio}: the new mail was told of");
        let timeouts = server.data.lock().unwrap().stream_timeouts.clone();
        assert_eq!(timeouts.first().map(String::as_str), Some("10"), "{timeouts:?}");
        let last = if grommunio { "1" } else { "10" };
        assert_eq!(timeouts.last().map(String::as_str), Some(last), "grommunio {grommunio}: {timeouts:?}");
    }
}

/// A server that sends its notifications late, in batches, in the middle of an answer (a test
/// lab's told of a new mail three to five minutes after it came, and the end of an answer never
/// came all at once with it): once a new mail is told of longer after the server had it than
/// [`crate::ews::LATE_AFTER_SECS`], by its clock, the answer open is let go and the next ones are
/// asked for a minute; the next start asks for a minute from the first, as this one learnt. A
/// server that tells at once keeps its ten minutes.
#[test]
fn a_server_that_tells_of_new_mail_late_is_asked_for_short_answers_at_once() {
    for late in [Duration::ZERO, Duration::from_millis(4500)] {
        let mut d = Data { streaming: true, stream_for: Duration::from_secs(30), notify_late: late, ..Default::default() };
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let server = serve(d);
        let store = crate::fake::tests_store(&format!("ews-listening-late-{}", late.as_millis()));
        let pool = start(&server, &store);
        eventually("listening", || count(&server, "GetStreamingEvents") >= 1);
        server.data.lock().unwrap().deliver(&inbox, &mail("Late news", "l1"), false, "2026-10-24T08:00:00Z");
        eventually("the new mail", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Late news")));
        let timeouts = || server.data.lock().unwrap().stream_timeouts.clone();
        if late.is_zero() {
            std::thread::sleep(Duration::from_millis(500));
            assert!(timeouts().iter().all(|t| t == "10"), "told at once: {:?}", timeouts());
        } else {
            // Asked again at once, for a minute: not at the end of the thirty-second answer.
            eventually("a short answer", || timeouts().last().is_some_and(|t| t == "1"));
            assert_eq!(timeouts().first().map(String::as_str), Some("10"));
        }
        assert!(pool.shutdown_within(Duration::from_secs(10)));
        // The next start: a minute from the first answer when it was seen late.
        let before = timeouts().len();
        let pool = start(&server, &store);
        eventually("listening again", || timeouts().len() > before);
        let first = timeouts().get(before).cloned().unwrap_or_default();
        assert_eq!(first, if late.is_zero() { "10" } else { "1" }, "late {late:?}: {:?}", timeouts());
        assert!(pool.shutdown_within(Duration::from_secs(10)));
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// The password changed on the server while the account listens (Active Directory keeps the
/// connections signed in and refuses new sign-ins): the notifications' answer, asked for again on
/// a connection of its own, is refused. A domain controller counts each refused sign-in toward
/// locking the account: they were asked for again with the same password, every few seconds and
/// then every quarter of an hour. Now once more at most (the sign-in done again for a password the
/// server took), and the account asks for its password, as when a request is refused.
#[test]
fn a_password_refused_to_the_notifications_isnt_sent_again() {
    let mut d = Data { streaming: true, stream_for: Duration::from_millis(300), ..Default::default() };
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-listening-refused");
    let pool = start(&server, &store);
    eventually("listening", || count(&server, "GetStreamingEvents") >= 1);
    server.data.lock().unwrap().password_changed = true;
    // Long enough for listening to start again several times (after 200 ms, twice as long each
    // time after).
    let mut asked = 0;
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end {
        if let Some(Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }) = pool.wait(Duration::from_millis(100)) {
            asked += 1;
        }
    }
    let refused = server.data.lock().unwrap().refused_sign_ins.clone();
    assert!(refused.iter().all(|op| op == "GetStreamingEvents"), "{refused:?}");
    // Refused, and done again once: the server took that password when the account started.
    assert_eq!(refused.len(), 2, "the password went {} times: {refused:?}", refused.len());
    assert_eq!(asked, 1, "the password asked for");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// How often the accounts below look at their Inbox (`POLL_FOR`, each account a name of its own).
const LOOK: Duration = Duration::from_millis(150);

/// [`start`], for an account of its own (`id`) that looks at its Inbox every [`LOOK`] and reads
/// its folders on `parallel` connections of their own beside the main one, as the app does.
fn start_looking(server: &Server, store: &Store, id: &str, parallel: usize) -> crate::worker::Pool {
    crate::worker::POLL_FOR.lock().unwrap().push((id.into(), LOOK));
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.opts.parallel = parallel;
    let account = AccountConfig {
        id: id.into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret(PASSWORD.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool
}

fn in_inbox(store: &Store, id: &str, subject: &str) -> bool {
    store.load_folder(id, "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == subject))
}

/// Issue #145, on a server that can't tell of changes: what's asked meanwhile (a colleague's
/// free/busy times, five times in a look's time) doesn't put the look at the Inbox off: the
/// looks count from the last, and one that's due goes ahead of the next job.
#[test]
fn whats_asked_meanwhile_doesnt_put_the_look_off() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-look-busy");
    let mut pool = start_looking(&server, &store, "look-busy", 0);
    server.data.lock().unwrap().deliver(&inbox, &mail("While busy", "w1"), false, "2026-11-28T15:00:00Z");
    let (from, to) = (1_795_000_000, 1_795_086_400);
    let mut read = false;
    // For twenty looks' time at most.
    for _ in 0..100 {
        pool.submit(Job::GetAvailability { account: "look-busy".into(), emails: vec!["ben@contoso.example".into()], from, to });
        std::thread::sleep(LOOK / 5);
        while pool.wait(Duration::ZERO).is_some() {}
        read = in_inbox(&store, "look-busy", "While busy");
        if read {
            break;
        }
    }
    assert!(read, "the Inbox looked at while things were asked");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Issue #145, on a server that can't tell of changes: a full sync that takes a while (a big
/// mailbox, a minute and more) looks at the Inbox between its folders when the look's time comes,
/// once it has read it, on one connection or with readers beside it; new mail waited for the
/// pass's end, then the calendars'.
fn a_long_full_sync_looks_at_the_inbox(id: &str, parallel: usize) {
    const OLD: usize = 8;
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    for n in 0..OLD {
        d.folder(&format!("Old {n}"), None, None, "IPF.Note");
    }
    let server = serve(d);
    let store = crate::fake::tests_store(id);
    let mut pool = start_looking(&server, &store, id, parallel);
    server.data.lock().unwrap().slow_mail_folders = Some(Duration::from_millis(500));
    pool.submit(Job::SyncAll { account: id.into() });
    // The Inbox read, the other folders to go: mail comes.
    until(
        &pool,
        "a folder past the Inbox",
        |e| matches!(e, Event::Status { status: SyncStatus::Syncing { folder }, .. } if folder.starts_with("Old")),
    );
    server.data.lock().unwrap().deliver(&inbox, &mail("During the full sync", "f1"), false, "2026-11-28T15:10:00Z");
    eventually("the new mail read", || in_inbox(&store, id, "During the full sync"));
    let done = server.data.lock().unwrap().slow_mail_folders_done;
    assert!(done < OLD, "read while the full sync went on, not after its {OLD} folders ({done} read)");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn a_long_full_sync_looks_at_the_inbox_between_its_folders() {
    a_long_full_sync_looks_at_the_inbox("look-long", 0);
}

#[test]
fn a_long_full_sync_on_readers_looks_at_the_inbox_meanwhile() {
    a_long_full_sync_looks_at_the_inbox("look-long-readers", 2);
}
