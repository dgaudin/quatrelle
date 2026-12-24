// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tests over the fake JMAP server.

use std::time::{Duration, Instant};

use quatrelle_model::job::Secret;
use quatrelle_model::{AccountConfig, Event, Flag, Job, Op, SyncStatus};
use quatrelle_store::Store;

use super::*;

mod put_back;
mod trust;
mod window;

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

mod subject;

/// A JMAP folder kept no more than the server's `maxObjectsInGet` (100 here) whatever it was
/// to keep, so Show more showed nothing more: the newest are asked a page at a time.
#[test]
fn a_jmap_folder_keeps_more_than_one_get() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    for n in 1..=250 {
        d.deliver(
            &inbox,
            &mail(&format!("Message {n}"), &format!("p{n}")),
            &["$seen"],
            &format!("2024-05-{:02}T{:02}:{:02}:00Z", 1 + n / 60, n % 24, n % 60),
        );
    }
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-pages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let c = crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default()).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::jmap::list_folders(&c, &mut st, "a1").unwrap();
    let opts = |window| crate::sync::SyncOptions { window, prefetch: 0, ..Default::default() };
    let r = crate::jmap::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts(1000)).unwrap();
    assert_eq!((store.load_folder("a1", "INBOX").unwrap().messages.len(), r.total), (250, 250));
    crate::jmap::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts(150)).unwrap();
    assert_eq!(store.load_folder("a1", "INBOX").unwrap().messages.len(), 150, "a window of 150 keeps 150");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reply to all sets `$answered` and `$repliedall` on the server in one `Email/set`, and reads
/// back as one; a reply to the sender and a forward set what they always set.
#[test]
fn a_reply_to_all_sets_both_keywords() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    let ids: Vec<String> = ["to all", "to one", "on"]
        .iter()
        .enumerate()
        .map(|(n, s)| d.deliver(&inbox, &mail(s, &format!("r{n}")), &["$seen"], &format!("2024-05-0{}T09:00:00Z", n + 1)))
        .collect();
    let server = serve(d);
    let store = crate::fake::tests_store("jmap-replied-all");
    let c = crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default()).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::jmap::list_folders(&c, &mut st, "a1").unwrap();
    let opts = crate::sync::SyncOptions { prefetch: 0, ..Default::default() };
    crate::jmap::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let cached = |subject: &str| store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == subject).cloned().unwrap();
    let sets = || server.data.lock().unwrap().calls.iter().filter(|c| c.as_str() == "Email/set").count();
    let before = sets();
    for (subject, flag, all) in [("to all", Flag::Answered, true), ("to one", Flag::Answered, false), ("on", Flag::Forwarded, false)] {
        crate::jmap::apply_remote(&c, &st, &Op::SetFlag { keys: vec![cached(subject).key], flag, on: true, all }).unwrap();
    }
    assert_eq!(sets() - before, 3, "one change each");
    let keywords = |n: usize| server.data.lock().unwrap().email(&ids[n]).map(|e| e.keywords.iter().cloned().collect::<Vec<_>>()).unwrap();
    assert_eq!(keywords(0), ["$answered", "$repliedall", "$seen"]);
    assert_eq!((keywords(1), keywords(2)), (vec!["$answered".to_string(), "$seen".into()], vec!["$forwarded".to_string(), "$seen".into()]));
    crate::jmap::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    assert!(cached("to all").flags.replied_all(), "{:?}", cached("to all").flags);
    let (one, on) = (cached("to one").flags, cached("on").flags);
    assert!(one.answered && !one.replied_all() && on.forwarded && !on.answered, "{one:?} {on:?}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// Issue #330: replies another program set from Friday 14:00 to Monday 08:30, formatted, keep
/// their times and formatting when saved with only their state changed; a changed text goes as
/// text alone, not beside a formatted copy of the old words.
#[test]
fn automatic_replies_keep_their_times_and_formatting_when_saved() {
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    let html = "<p><b>Away</b> until Monday</p>";
    d.vacation = serde_json::json!({
        "isEnabled": true, "subject": "Away", "textBody": "Away until Monday", "htmlBody": html,
        "fromDate": "2026-12-04T14:00:00Z", "toDate": "2026-12-07T08:30:00Z",
    });
    let server = serve(d);
    let c = crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default()).unwrap();
    let read = c.vacation().unwrap();
    assert_eq!((read.starts.as_deref(), read.ends.as_deref()), (Some("2026-12-04T14:00:00Z"), Some("2026-12-07T08:30:00Z")));
    assert!(read.formatted && read.text == "Away until Monday", "{read:?}");
    c.set_vacation(&quatrelle_model::job::Vacation { enabled: false, ..read.clone() }).unwrap();
    {
        let v = server.data.lock().unwrap().vacation.clone();
        assert_eq!((v["isEnabled"].as_bool(), v["htmlBody"].as_str()), (Some(false), Some(html)), "{v}");
        assert_eq!((v["fromDate"].as_str(), v["toDate"].as_str()), (Some("2026-12-04T14:00:00Z"), Some("2026-12-07T08:30:00Z")));
    }
    c.set_vacation(&quatrelle_model::job::Vacation { text: "Back on Tuesday".into(), html: None, ..read }).unwrap();
    let v = server.data.lock().unwrap().vacation.clone();
    assert_eq!((v["textBody"].as_str(), v["htmlBody"].is_null()), (Some("Back on Tuesday"), true), "{v}");
    // Written from the rich editor: the HTML as given, its plain words beside it, read back the same.
    let read = c.vacation().unwrap();
    c.set_vacation(&quatrelle_model::job::Vacation { text: "Back Tuesday".into(), html: Some("<div><b>Back</b> Tuesday</div>".into()), ..read })
        .unwrap();
    let v = server.data.lock().unwrap().vacation.clone();
    assert_eq!((v["textBody"].as_str(), v["htmlBody"].as_str()), (Some("Back Tuesday"), Some("<div><b>Back</b> Tuesday</div>")), "{v}");
    assert_eq!(c.vacation().unwrap().html.as_deref(), Some("<div><b>Back</b> Tuesday</div>"));
    // An empty text beside the HTML: the HTML's words are the reply (it showed blank).
    server.data.lock().unwrap().vacation = serde_json::json!({"isEnabled": true, "textBody": "", "htmlBody": "<p>Gone <b>fishing</b></p>"});
    let v = c.vacation().unwrap();
    assert!(v.text.contains("Gone") && v.text.contains("fishing") && v.formatted, "{v:?}");
}

/// Gap #7: searching a JMAP server (`Email/query` with a filter) for mail past the window.
#[test]
fn a_jmap_server_is_searched_past_the_window() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    let mut ids = Vec::new();
    for n in 1..=25 {
        ids.push(
            d.deliver(
                &inbox,
                &format!(
                    "From: Zoe Park <zoe@x.example>\r\nTo: me@x.example\r\nSubject: Message {n}\r\nMessage-ID: <s{n}@x>\r\n\r\nBody tag{n}.\r\n"
                )
                .into_bytes(),
                if n <= 5 { &[] } else { &["$seen"] },
                &format!("2024-05-{n:02}T09:00:00Z"),
            ),
        );
    }
    let server = serve(d);
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    let data = server.data.clone();
    crate::fake::search_the_server_past_the_window("jmap-search", account, PASSWORD, &|n, read| {
        let mut d = data.lock().unwrap();
        let id = ids[n as usize - 1].clone();
        if read {
            d.emails.iter_mut().filter(|e| e.id == id).for_each(|e| {
                e.keywords.insert("$seen".into());
            });
        } else {
            d.emails.retain(|e| e.id != id);
        }
    });
}

fn mail(subject: &str, id: &str) -> Vec<u8> {
    format!("From: Zoe Park <zoe@studio.example>\r\nTo: {USER}\r\nSubject: {subject}\r\nMessage-ID: <{id}@x>\r\n\r\nHello about {subject}.\r\n")
        .into_bytes()
}

/// A rename, then a change naming the folder by its new name, with the folder listing in
/// between failing once (a busy server): the change waits for a fresh listing and is made,
/// not dropped as refused for want of the folder's id. (Seen once in CI: "never: deleted".)
#[test]
fn a_change_after_a_rename_outlives_a_failed_listing() {
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    d.mailbox("Sent", None, Some("sent"));
    d.mailbox("Old name", None, None);
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-relist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    // Both queued before the worker gets to them, the listing after the rename failing.
    data.lock().unwrap().fail_mailbox_get = 1;
    store.add_op("a1", Op::RenameFolder { from: "Old name".into(), to: "Clients".into() }).unwrap();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::DeleteFolder { path: "Clients".into() } });
    eventually("renamed, then deleted", || {
        let d = data.lock().unwrap();
        d.by_name("Old name").is_none() && d.by_name("Clients").is_none()
    });
    assert_eq!(data.lock().unwrap().fail_mailbox_get, 0, "the listing did fail once");
    let mut failed = Vec::new();
    while let Some(e) = pool.wait(Duration::from_millis(200)) {
        if let Event::OpFailed { op, error, .. } = e {
            failed.push(format!("{op:?}: {error}"));
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(dir);
}

/// A folder renamed by another client since the last listing, then deleted here by its new
/// name: JMAP knows it by an id only the listing gives, so the first try finds no such folder.
/// Listed again, the delete is made, not refused for want of the id (a lookup that found
/// nothing isn't a rights refusal: those alone are not tried again).
#[test]
fn a_folder_the_listing_missed_is_found_by_listing_again() {
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    d.mailbox("Sent", None, Some("sent"));
    d.mailbox("Old name", None, None);
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-missed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    // Renamed on the server behind the listing's back: no push, no change to read.
    data.lock().unwrap().mailboxes.iter_mut().filter(|m| m.name == "Old name").for_each(|m| m.name = "Clients".into());
    pool.submit(Job::Apply { account: "a1".into(), op: Op::DeleteFolder { path: "Clients".into() } });
    let seen =
        until(&pool, "the delete done or refused", |e| matches!(e, Event::OpFailed { .. }) || data.lock().unwrap().by_name("Clients").is_none());
    let refused: Vec<String> = seen.iter().filter_map(|e| if let Event::OpFailed { error, .. } = e { Some(error.clone()) } else { None }).collect();
    assert!(refused.is_empty(), "{refused:?}");
    eventually("deleted", || data.lock().unwrap().by_name("Clients").is_none());
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_jmap_account_syncs_changes_and_sends() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    d.mailbox("Sent", None, Some("sent"));
    d.mailbox("Trash", None, Some("trash"));
    let projects = d.mailbox("Projects", None, None);
    let first = d.deliver(&inbox, &mail("Storyboard", "m1"), &["$seen"], "2024-05-06T09:00:00Z");
    let second = d.deliver(&inbox, &mail("Sound mix", "m2"), &[], "2024-05-06T10:00:00Z");
    d.deliver(&projects, &mail("Plan", "m3"), &["$seen", "$label1"], "2024-05-01T10:00:00Z");
    let server = serve(d);
    let data = server.data.clone();

    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        name: "Me".into(),
        email: USER.into(),
        username: USER.into(),
        jmap: Some(server.base.clone()),
        ..Default::default()
    };
    assert!(!account.is_local());

    // A wrong password is reported, not retried.
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from("nope")) });
    until(&pool, "password prompt", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));

    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
    let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let folders = seen
        .iter()
        .find_map(|e| match e {
            Event::Folders { folders, .. } => Some(folders.clone()),
            _ => None,
        })
        .unwrap();
    let paths: Vec<&str> = folders.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["INBOX", "Sent", "Trash", "Projects"]);
    assert_eq!((folders[0].total, folders[0].unread), (2, 1), "counts come with the list");
    let st = store.load_folder("a1", "INBOX").unwrap();
    let subjects: Vec<&str> = st.messages.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, ["Sound mix", "Storyboard"], "newest first");
    assert!(st.messages[1].flags.seen && !st.messages[0].flags.seen);
    assert_eq!(st.messages[0].from.email, "zoe@studio.example");
    assert!(st.messages[0].preview.contains("Hello about"));
    assert!(store.has_body(&st.messages[0].key), "the newest sources are downloaded");
    let plan = store.load_folder("a1", "Projects").unwrap();
    assert!(plan.messages[0].flags.has("$label1"), "keywords become categories");

    // Open a message whose source isn't cached.
    let key = st.messages[0].key.clone();
    store.remove_body(&key);
    pool.submit(Job::FetchBody { key: key.clone() });
    until(&pool, "body", |e| matches!(e, Event::Body { key: k, raw } if *k == key && raw.starts_with(b"From:")));

    // Mark read, then move: the cache at once, the server right after.
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on: true, all: false } });
    eventually("the server has the flag", || data.lock().unwrap().email(&second).unwrap().keywords.contains("$seen"));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key.clone()], to: "Projects".into() } });
    eventually("moved on the server", || data.lock().unwrap().email(&second).unwrap().mailboxes == [projects.clone()].into());
    until(
        &pool,
        "the move shows in Projects",
        |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Projects"),
    );
    assert!(
        store.load_folder("a1", "Projects").unwrap().messages.iter().any(|m| m.subject == "Sound mix" && m.key.uid == key.uid),
        "same message, same number"
    );

    // Folders: create inside Projects, rename it, delete it.
    pool.submit(Job::Apply { account: "a1".into(), op: Op::CreateFolder { path: "Projects/Caf&AOk-".into() } });
    eventually("created", || data.lock().unwrap().by_name("Café").is_some_and(|m| m.parent.as_deref() == Some(projects.as_str())));
    until(&pool, "folder list", |e| matches!(e, Event::Folders { folders, .. } if folders.iter().any(|f| f.path == "Projects/Caf&AOk-")));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::RenameFolder { from: "Projects/Caf&AOk-".into(), to: "Clients".into() } });
    eventually("renamed", || data.lock().unwrap().by_name("Clients").is_some_and(|m| m.parent.is_none()));
    until(&pool, "renamed in the list", |e| matches!(e, Event::Folders { folders, .. } if folders.iter().any(|f| f.path == "Clients")));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::DeleteFolder { path: "Clients".into() } });
    eventually("deleted", || data.lock().unwrap().by_name("Clients").is_none());

    // New mail arrives: the server pushes the change and the Inbox updates by itself (once
    // the worker is listening again after its last sync).
    eventually("listening for changes", || !data.lock().unwrap().listeners.is_empty());
    data.lock().unwrap().deliver(&inbox, &mail("Festival poster", "m4"), &[], "2024-05-07T08:00:00Z");
    until(&pool, "new mail, pushed", |e| {
        matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "INBOX")
            && store.load_folder("a1", "INBOX").unwrap().messages.first().is_some_and(|m| m.subject == "Festival poster")
    });

    // Mailbox settings: the space used, automatic replies, emptying Deleted Items.
    assert!(seen.iter().any(|e| matches!(e, Event::Quota { used, limit: 1_000_000, .. } if *used > 0)), "the quota comes with a full sync");
    pool.submit(Job::GetVacation { account: "a1".into() });
    until(&pool, "replies read", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if !v.enabled));
    let away = quatrelle_model::job::Vacation {
        enabled: true,
        subject: "Away".into(),
        text: "Back on Monday".into(),
        from: Some("2026-10-15".into()),
        until: Some("2026-10-20".into()),
        starts: Some("2026-10-15T00:00:00Z".into()),
        ends: Some("2026-10-20T23:59:59Z".into()),
        ..Default::default()
    };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: away.clone() });
    until(&pool, "replies on", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if *v == away));
    assert_eq!(data.lock().unwrap().vacation["toDate"], "2026-10-20T23:59:59Z");
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: quatrelle_model::job::Vacation { text: "refuse".into(), ..away.clone() } });
    until(&pool, "a refused change", |e| matches!(e, Event::Vacation { vacation: Some(v), error: Some(_), .. } if *v == away));
    let trash = data.lock().unwrap().by_name("Trash").unwrap().id.clone();
    for i in 0..3 {
        data.lock().unwrap().deliver(&trash, &mail(&format!("Old {i}"), &format!("t{i}")), &[], "2024-01-01T00:00:00Z");
    }
    pool.submit(Job::Apply { account: "a1".into(), op: Op::EmptyFolder { path: "Trash".into() } });
    eventually("Trash emptied", || !data.lock().unwrap().emails.iter().any(|e| e.mailboxes.contains(&trash)));

    // Delete for good.
    let gone = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Storyboard").unwrap().key.clone();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Expunge { keys: vec![gone], tidy: false } });
    eventually("destroyed", || data.lock().unwrap().email(&first).is_none());

    // Send: stored in Sent, then submitted.
    let raw = b"From: me@studio.example\r\nTo: zoe@studio.example\r\nSubject: e2e\r\nMessage-ID: <e2e@x>\r\n\r\nhi\r\n".to_vec();
    let send = |id: u64, to: &str| Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id,
        raw: raw.clone(),
        from: USER.into(),
        recipients: vec![to.into()],
        sent_folder: Some("Sent".into()),
    };
    pool.submit(send(7, "zoe@studio.example"));
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    until(&pool, "the copy in Sent", |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Sent"));
    {
        let d = data.lock().unwrap();
        let (email, from, rcpt) = d.submissions.last().unwrap().clone();
        assert_eq!((from.as_str(), rcpt), (USER, vec!["zoe@studio.example".to_string()]));
        assert!(d.email(&email).unwrap().keywords.contains("$seen"));
    }
    assert_eq!(store.load_folder("a1", "Sent").unwrap().messages[0].subject, "e2e");
    // Refused by the server: reported, and no copy left in Sent.
    let sent_before = data.lock().unwrap().emails.len();
    pool.submit(send(8, "nobody@studio.example"));
    until(&pool, "refused", |e| matches!(e, Event::SendFailed { id: 8, error, unconfirmed: false, .. } if error.contains("no such recipient")));
    assert_eq!(data.lock().unwrap().emails.len(), sent_before);

    // A draft replaces its earlier copy.
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft one", "d1"), folder: "Sent".into(), replaces: None });
    until(&pool, "draft", |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Sent"));
    let draft = store.load_folder("a1", "Sent").unwrap().messages.iter().find(|m| m.subject == "Draft one").unwrap().key.clone();
    assert!(store.load_folder("a1", "Sent").unwrap().find(draft.uid).unwrap().flags.draft);
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft two", "d2"), folder: "Sent".into(), replaces: Some(draft) });
    eventually("one draft left", || {
        let d = data.lock().unwrap();
        d.emails.iter().filter(|e| e.keywords.contains("$draft")).count() == 1
    });
    // Saved again before the folder was listed after that save (no copy known to replace, the
    // same Message-ID): the copy of that Message-ID goes too (#462).
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft three", "d2"), folder: "Sent".into(), replaces: None });
    let drafts = || {
        let d = data.lock().unwrap();
        d.emails
            .iter()
            .filter(|e| e.keywords.contains("$draft"))
            .map(|e| d.blobs.get(&e.blob).is_some_and(|b| String::from_utf8_lossy(b).contains("Draft three")))
            .collect::<Vec<_>>()
    };
    eventually("the earlier copy of the same Message-ID replaced", || drafts() == [true]);

    // The numbering survives a restart.
    let numbers = jmap_number(&store, &second);
    pool.submit(Job::Remove { account: "a1".into() });
    assert_eq!(numbers, Some(key.uid));
    assert!(data.lock().unwrap().calls.iter().any(|c| c == "EmailSubmission/set"));
    let _ = std::fs::remove_dir_all(dir);
}

/// For trying the browser app by hand: a sample JMAP server at http://127.0.0.1:8775 (or
/// `QUATRELLE_FAKE_JMAP_PORT`) for ten minutes, signing in as `me@studio.example` / `pw`.
/// `cargo test -p quatrelle-net serve_for_the_browser -- --ignored --nocapture`
#[test]
#[ignore]
fn serve_for_the_browser() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    d.mailbox("Drafts", None, Some("drafts"));
    d.mailbox("Sent", None, Some("sent"));
    d.mailbox("Trash", None, Some("trash"));
    let projects = d.mailbox("Projects", None, None);
    d.deliver(&inbox, &mail("Storyboard", "m1"), &["$seen"], "2026-10-14T09:00:00Z");
    d.deliver(&inbox, &mail("Sound mix", "m2"), &[], "2026-10-15T06:00:00Z");
    d.deliver(&projects, &mail("Plan", "m3"), &["$seen"], "2026-10-01T10:00:00Z");
    // `QUATRELLE_FAKE_COUNT`: that many older ones in Projects ("Message 1" the oldest, each
    // body `needle-<n>`), for more mail than the page keeps (gap #7).
    let count: u32 = std::env::var("QUATRELLE_FAKE_COUNT").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    for n in 1..=count.min(20_000) {
        let raw = format!(
            "From: Zoe Park <zoe@studio.example>\r\nTo: {USER}\r\nSubject: Message {n}\r\nMessage-ID: <old{n}@x>\r\n\r\nOld body needle-{n}.\r\n"
        );
        let at = format!("2025-01-{:02}T{:02}:{:02}:00Z", 1 + n / 1440, n / 60 % 24, n % 60);
        d.deliver(&projects, raw.as_bytes(), &["$seen"], &at);
    }
    let port = std::env::var("QUATRELLE_FAKE_JMAP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8775);
    let server = serve_at(d, port);
    println!("JMAP at {}/.well-known/jmap ({USER} / {PASSWORD})", server.base);
    // New mail now and then, to watch push bring it in.
    for n in 1..=10 {
        std::thread::sleep(Duration::from_secs(60));
        let subject = format!("Pushed message {n}");
        server.data.lock().unwrap().deliver(&inbox, &mail(&subject, &format!("push{n}")), &[], "2026-10-15T12:00:00Z");
        println!("delivered {subject}");
    }
}

fn jmap_number(store: &Store, id: &str) -> Option<u32> {
    let mut st = crate::jmap::State::load(store, "a1").unwrap();
    let known = st.id(1).is_some() || st.id(2).is_some();
    known.then(|| st.number(id).unwrap())
}

/// A JMAP account the server made with no identity to send from (Stalwart's new accounts):
/// one is made for the address, and the mail goes; the next sends use it.
#[test]
fn an_account_with_no_identity_gets_one_and_sends() {
    let mut d = Data { no_identity: true, ..Default::default() };
    d.mailbox("Inbox", None, Some("inbox"));
    d.mailbox("Sent", None, Some("sent"));
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-identity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        name: "Me".into(),
        email: USER.into(),
        username: USER.into(),
        jmap: Some(server.base.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let raw = b"From: me@studio.example\r\nTo: zoe@studio.example\r\nSubject: first\r\nMessage-ID: <id1@x>\r\n\r\nhi\r\n".to_vec();
    for id in [1, 2] {
        pool.submit(Job::Send {
            options: Default::default(),
            account: "a1".into(),
            id,
            raw: raw.clone(),
            from: USER.into(),
            recipients: vec!["zoe@studio.example".into()],
            sent_folder: Some("Sent".into()),
        });
        until(&pool, "sent", |e| matches!(e, Event::Sent { id: i, .. } if *i == id));
    }
    let d = data.lock().unwrap();
    assert_eq!(d.made_identities, [USER.to_string()], "made once, then used");
    assert_eq!(d.submissions.len(), 2);
    drop(d);
    drop(pool);
    let _ = std::fs::remove_dir_all(dir);
}

/// A copy of a draft that another client moved out of the drafts folder isn't destroyed when
/// a save of the same Message-ID expunges the "earlier copies" (#462): an API server's ids
/// follow a message from folder to folder, so the local listing can still show it in the
/// drafts folder — only the copies the server still has there are expunged.
#[test]
fn a_draft_copy_moved_out_by_another_client_is_not_expunged() {
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    let _drafts = d.mailbox("Drafts", None, Some("drafts"));
    let archive = d.mailbox("Archive", None, None);
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-moved-draft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let subject_of = |data: &Data, id: &str| data.blobs.get(&data.email(id).unwrap().blob).map(|b| String::from_utf8_lossy(b).contains("Draft one"));
    // A draft saved, and listed in the local cache of Drafts.
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft one", "d1"), folder: "Drafts".into(), replaces: None });
    eventually("the draft filed and listed", || store.load_folder("a1", "Drafts").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Draft one")));
    let filed = data.lock().unwrap().emails.iter().find(|e| e.keywords.contains("$draft")).unwrap().id.clone();
    assert!(subject_of(&data.lock().unwrap(), &filed).unwrap());
    // Another client moves the copy to Archive: the server knows, the local listing doesn't yet.
    data.lock().unwrap().emails.iter_mut().find(|e| e.id == filed).unwrap().mailboxes = [archive.clone()].into();
    // A save of the same Message-ID, before the folder is listed again: its "earlier copy"
    // must not be expunged — it isn't in Drafts on the server anymore.
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft two", "d1"), folder: "Drafts".into(), replaces: None });
    eventually("the new draft filed", || {
        let d = data.lock().unwrap();
        d.emails.iter().filter(|e| e.keywords.contains("$draft")).count() == 2
    });
    let moved = data.lock().unwrap().email(&filed).cloned();
    assert!(moved.is_some(), "the moved copy wasn't destroyed");
    assert_eq!(moved.unwrap().mailboxes, [archive].into(), "still in Archive");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(dir);
}

/// The copy a save replaces, sent from another device meanwhile (in Sent on the server, under the
/// same id): an API server's ids follow a message from folder to folder, so it isn't expunged —
/// it would be the message sent, destroyed for good.
#[test]
fn a_replaced_copy_moved_out_by_another_client_is_not_expunged() {
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    let _drafts = d.mailbox("Drafts", None, Some("drafts"));
    let sent = d.mailbox("Sent", None, Some("sent"));
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-replaced-moved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft one", "d1"), folder: "Drafts".into(), replaces: None });
    eventually("the draft filed and listed", || store.load_folder("a1", "Drafts").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Draft one")));
    let key = store.load_folder("a1", "Drafts").unwrap().messages.iter().find(|m| m.subject == "Draft one").unwrap().key.clone();
    let filed = data.lock().unwrap().emails.iter().find(|e| e.keywords.contains("$draft")).unwrap().id.clone();
    // Sent from another device: in Sent on the server, the local listing doesn't know yet.
    data.lock().unwrap().emails.iter_mut().find(|e| e.id == filed).unwrap().mailboxes = [sent.clone()].into();
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft two", "d1"), folder: "Drafts".into(), replaces: Some(key) });
    eventually("the new draft filed", || {
        let d = data.lock().unwrap();
        d.emails.iter().any(|e| d.blobs.get(&e.blob).is_some_and(|b| String::from_utf8_lossy(b).contains("Draft two")))
    });
    std::thread::sleep(Duration::from_millis(300));
    let moved = data.lock().unwrap().email(&filed).cloned();
    assert!(moved.is_some(), "the message sent from elsewhere wasn't destroyed");
    assert_eq!(moved.unwrap().mailboxes, [sent].into(), "still in Sent");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(dir);
}
