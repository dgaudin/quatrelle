// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An on-premises Exchange account through the worker: syncing, folder edits, sending and automatic replies, sign-in.

use super::*;

/// Folder edits queued back to back (create, rename, move into it, create and delete):
/// each must find the folder ids the previous one produced, within one replay.
#[test]
fn folder_edits_queued_together_each_find_their_folder() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-folder-burst");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    // All submitted at once, before the first reaches the server.
    for op in [
        Op::CreateFolder { path: "Drafts 2".into() },
        Op::RenameFolder { from: "Drafts 2".into(), to: "Clients".into() },
        Op::Move { keys: vec![key], to: "Clients".into() },
        Op::CreateFolder { path: "Old".into() },
        Op::DeleteFolder { path: "Old".into() },
    ] {
        pool.submit(Job::Apply { account: "a1".into(), op });
    }
    eventually("all made on the server", || {
        let d = data.lock().unwrap();
        let clients = d.by_name("Clients").map(|f| f.id.clone());
        clients.is_some_and(|c| d.items.iter().any(|i| i.folder == c))
            && d.by_name("Drafts 2").is_none()
            && d.by_name("Old").is_none()
            && store.load_ops("a1").unwrap().is_empty()
    });
    drop(pool);
}

/// A move of two items, one of which the server already moved (a rule, or another client): the
/// other still moves, and nothing is reported as failed.
#[test]
fn a_move_of_an_item_already_gone_moves_the_rest_quietly() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let trash = d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    d.deliver(&inbox, &mail("Sound mix", "m2"), false, "2024-05-06T10:00:00Z");
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-move-gone");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let keys: Vec<_> = store.load_folder("a1", "INBOX").unwrap().messages.iter().map(|m| m.key.clone()).collect();
    assert_eq!(keys.len(), 2);
    let kept = data.lock().unwrap().items.pop().map(|i| i.id);
    assert!(kept.is_some());
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys, to: "Deleted Items".into() } });
    eventually("the other item moved", || {
        let d = data.lock().unwrap();
        d.items.len() == 1 && d.items.iter().all(|i| i.folder == trash)
    });
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            assert!(!matches!(e, Event::OpFailed { .. }), "a move of an item already gone isn't a failure: {e:?}");
        }
    }
    drop(pool);
}

#[test]
fn an_on_premises_exchange_account_works_through_ews() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Drafts", None, Some("drafts"), "IPF.Note");
    let sent = d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    let trash = d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    d.folder("Outbox", None, Some("outbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let projects = d.folder("Projects", None, None, "IPF.Note");
    d.folder("2024", Some(&projects), None, "IPF.Note");
    let first = d.deliver(&inbox, &mail("Storyboard", "m1"), true, "2024-05-06T09:00:00Z");
    let second = d.deliver(&inbox, &mail("Sound mix", "m2"), false, "2024-05-06T10:00:00Z");
    d.deliver(&projects, &mail("Plan", "m3"), true, "2024-05-01T10:00:00Z");
    let server = serve(d);
    let data = server.data.clone();

    let dir = std::env::temp_dir().join(format!("quatrelle-ews-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        name: "Riley".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    assert!(!account.is_local() && account.is_api());

    // A wrong password means signing in again.
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from("wrong")) });
    until(&pool, "sign in again", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));

    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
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
    // The Outbox is listed, where a message sent with Delay Delivery waits for its time.
    assert_eq!(paths, ["Deleted Items", "Drafts", "INBOX", "Outbox", "Projects", "Projects/2024", "Sent Items"], "pages followed; no calendar");
    assert_eq!(folders.iter().find(|f| f.path == "Outbox").map(|f| f.role), Some(quatrelle_model::FolderRole::Outbox));
    let inbox_folder = folders.iter().find(|f| f.path == "INBOX").unwrap();
    assert_eq!((inbox_folder.total, inbox_folder.unread), (2, 1));
    let st = store.load_folder("a1", "INBOX").unwrap();
    let subjects: Vec<&str> = st.messages.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, ["Sound mix", "Storyboard"], "newest first");
    assert!(st.messages[1].flags.seen && !st.messages[0].flags.seen);
    assert_eq!(st.messages[0].from.email, "zoe@contoso.example");
    assert!(store.has_body(&st.messages[0].key), "the newest sources are downloaded");
    assert!(data.lock().unwrap().handshakes <= 2, "NTLM signs in the connection once, not every request");

    // Open a message whose source isn't cached.
    let key = st.messages[0].key.clone();
    store.remove_body(&key);
    pool.submit(Job::FetchBody { key: key.clone() });
    until(&pool, "body", |e| matches!(e, Event::Body { key: k, raw } if *k == key && raw.starts_with(b"From:")));

    // Read, flag, move (Exchange gives the moved message a new id).
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on: true, all: false } });
    eventually("read on the server", || data.lock().unwrap().items.iter().any(|i| i.id == second && i.read));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Flagged, on: true, all: false } });
    eventually("flagged on the server", || data.lock().unwrap().items.iter().any(|i| i.id == second && i.flagged));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key.clone()], to: "Projects".into() } });
    eventually("moved on the server", || {
        data.lock().unwrap().items.iter().any(|i| i.folder == projects && String::from_utf8_lossy(&i.raw).contains("Sound mix"))
    });
    until(
        &pool,
        "the move shows in Projects",
        |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Projects"),
    );
    eventually("in Projects here, flagged", || {
        store.load_folder("a1", "Projects").unwrap().messages.iter().any(|m| m.subject == "Sound mix" && m.flags.flagged)
    });

    // Folders: create, rename and move to the top, delete.
    pool.submit(Job::Apply { account: "a1".into(), op: Op::CreateFolder { path: "Projects/Caf&AOk-".into() } });
    eventually("created", || data.lock().unwrap().by_name("Café").is_some_and(|f| f.parent == projects));
    until(&pool, "folder list", |e| matches!(e, Event::Folders { folders, .. } if folders.iter().any(|f| f.path == "Projects/Caf&AOk-")));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::RenameFolder { from: "Projects/Caf&AOk-".into(), to: "Clients".into() } });
    eventually("renamed", || data.lock().unwrap().by_name("Clients").is_some_and(|f| f.parent == "ROOT"));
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
        ..Default::default()
    };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: away.clone() });
    until(&pool, "replies on", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if *v == away));
    assert_eq!(data.lock().unwrap().oof.0, "Scheduled");
    // Another reply for people outside the organisation, to the user's contacts only.
    let split = quatrelle_model::job::Vacation { external: Some("Out of office".into()), outside: "known".into(), ..away.clone() };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: split.clone() });
    until(&pool, "two replies", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if *v == split));
    let oof = data.lock().unwrap().oof.clone();
    assert_eq!((oof.4.as_str(), oof.5.as_str()), ("Out of office", "Known"));
    // Replies written in the rich editor go as the HTML given, and come back as it.
    let rich = quatrelle_model::job::Vacation {
        text: "Back Monday".into(),
        html: Some("<div><b>Back</b> Monday</div>".into()),
        external: Some("Out".into()),
        external_html: Some("<div><i>Out</i></div>".into()),
        ..away.clone()
    };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: rich.clone() });
    until(
        &pool,
        "formatted replies",
        |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if v.html == rich.html && v.external_html == rich.external_html && v.formatted),
    );
    let oof = data.lock().unwrap().oof.clone();
    assert_eq!((oof.3.as_str(), oof.4.as_str()), ("<div><b>Back</b> Monday</div>", "<div><i>Out</i></div>"));
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: away.clone() });
    until(&pool, "one reply again", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if *v == away));
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: quatrelle_model::job::Vacation { text: "refuse".into(), ..away.clone() } });
    until(&pool, "a refused change", |e| matches!(e, Event::Vacation { vacation: Some(v), error: Some(_), .. } if *v == away));

    // Empty Deleted Items; delete for good.
    for i in 0..3 {
        data.lock().unwrap().deliver(&trash, &mail(&format!("Old {i}"), &format!("t{i}")), true, "2024-01-01T00:00:00Z");
    }
    pool.submit(Job::Apply { account: "a1".into(), op: Op::EmptyFolder { path: "Deleted Items".into() } });
    eventually("emptied", || !data.lock().unwrap().items.iter().any(|i| i.folder == trash));
    // As Outlook's Cached Exchange Mode does (`SoftDelete`): Recover Deleted Items brings it back.
    assert_eq!(data.lock().unwrap().recoverable.iter().filter(|i| i.folder == trash).count(), 3, "emptied into Recoverable Items");
    let gone = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Storyboard").unwrap().key.clone();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Expunge { keys: vec![gone], tidy: false } });
    eventually("deleted for good", || !data.lock().unwrap().items.iter().any(|i| i.id == first));
    assert!(data.lock().unwrap().recoverable.iter().any(|i| i.id == first), "recoverable, as Shift+Delete in Outlook");

    // Send: the Bcc goes in the MIME for Exchange; Sent Items has the copy.
    let raw = b"From: riley@contoso.example\r\nTo: zoe@contoso.example\r\nSubject: e2e\r\nMessage-ID: <e2e@x>\r\n\r\nhi\r\n".to_vec();
    let send = |id: u64, to: Vec<String>| Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id,
        raw: raw.clone(),
        from: "riley@contoso.example".into(),
        recipients: to,
        sent_folder: Some("Sent Items".into()),
    };
    pool.submit(send(7, vec!["zoe@contoso.example".into(), "boss@contoso.example".into()]));
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    let out = String::from_utf8(data.lock().unwrap().sent.last().unwrap().clone()).unwrap();
    assert!(out.starts_with("Bcc: boss@contoso.example\r\nFrom:"), "{out}");
    assert!(data.lock().unwrap().items.iter().any(|i| i.folder == sent));
    pool.submit(send(8, vec!["nobody@contoso.example".into()]));
    until(&pool, "refused", |e| matches!(e, Event::SendFailed { id: 8, .. }));

    // A draft replaces its earlier copy.
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft one", "d1"), folder: "Drafts".into(), replaces: None });
    until(&pool, "draft", |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Drafts"));
    let draft = store.load_folder("a1", "Drafts").unwrap().messages.iter().find(|m| m.subject == "Draft one").unwrap().key.clone();
    assert!(store.load_folder("a1", "Drafts").unwrap().messages.iter().any(|m| m.flags.draft));
    let one = data.lock().unwrap().items.iter().find(|i| i.draft).map(|i| i.id.clone()).unwrap();
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: mail("Draft two", "d2"), folder: "Drafts".into(), replaces: Some(draft) });
    eventually("one draft left", || {
        let d = data.lock().unwrap();
        d.items.iter().filter(|i| i.draft).count() == 1 && !d.items.iter().any(|i| i.id == one)
    });
    // Quatrelle's own tidying, unlike the user's deleting: purged (`HardDelete`), as Outlook,
    // which saves a draft in place, leaves no earlier copy among the recoverable items.
    let d = data.lock().unwrap();
    assert!(d.purged.iter().any(|i| i.id == one) && !d.recoverable.iter().any(|i| i.id == one), "the earlier copy purged");
    drop(d);
    // The copy of a draft sent or discarded (the engine's `tidy`): purged too.
    eventually("the new copy listed", || store.load_folder("a1", "Drafts").unwrap().messages.iter().any(|m| m.subject == "Draft two"));
    let two = store.load_folder("a1", "Drafts").unwrap().messages.iter().find(|m| m.subject == "Draft two").unwrap().key.clone();
    let two_id = data.lock().unwrap().items.iter().find(|i| i.draft).map(|i| i.id.clone()).unwrap();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Expunge { keys: vec![two], tidy: true } });
    eventually("its copy gone", || !data.lock().unwrap().items.iter().any(|i| i.draft));
    let d = data.lock().unwrap();
    assert!(d.purged.iter().any(|i| i.id == two_id) && !d.recoverable.iter().any(|i| i.id == two_id), "a sent draft's copy purged");
    drop(d);
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #330: replies set in Outlook from Friday 14:00 to Monday 08:30, formatted, are saved
/// back as they were when only their state changes: they became all of Friday to the end of
/// Monday, in plain text. A reply whose words change is written as its text.
#[test]
fn automatic_replies_keep_their_times_and_formatting_when_saved() {
    use quatrelle_model::job::Vacation;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let html = "<html><body><p><b>Away</b> until <a href=\"https://example.org\">Monday</a></p><p>Riley</p></body></html>";
    let outside = "<p><i>Out of office</i></p>";
    d.oof =
        ("Scheduled".into(), "2026-12-04T14:00:00.000000Z".into(), "2026-12-07T08:30:00.000000Z".into(), html.into(), outside.into(), "All".into());
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let read = c.vacation().unwrap();
    assert_eq!((read.starts.as_deref(), read.ends.as_deref()), (Some("2026-12-04T14:00:00Z"), Some("2026-12-07T08:30:00Z")));
    assert_eq!((read.from.as_deref(), read.until.as_deref()), (Some("2026-12-04"), Some("2026-12-07")));
    assert!(read.formatted && read.text.contains("Away") && read.text.contains("Monday"), "{read:?}");
    c.set_vacation(&Vacation { enabled: false, ..read.clone() }).unwrap();
    c.set_vacation(&read).unwrap();
    {
        let d = server.data.lock().unwrap();
        let (state, start, end, inside, out, _) = d.oof.clone();
        assert_eq!((state.as_str(), start.as_str(), end.as_str()), ("Scheduled", "2026-12-04T14:00:00Z", "2026-12-07T08:30:00Z"));
        assert_eq!((inside.as_str(), out.as_str()), (html, outside), "the formatting kept");
    }
    // No one outside answered (as the dialog saves it, with no reply for outside): theirs is
    // left as it was; it became the reply inside.
    c.set_vacation(&Vacation { outside: "none".into(), external: None, ..read.clone() }).unwrap();
    {
        let d = server.data.lock().unwrap();
        assert_eq!((d.oof.4.as_str(), d.oof.5.as_str()), (outside, "None"));
    }
    c.set_vacation(&Vacation { text: "Back on Tuesday".into(), html: None, ..read }).unwrap();
    let d = server.data.lock().unwrap();
    assert_eq!((d.oof.3.as_str(), d.oof.4.as_str()), ("Back on Tuesday", outside), "the changed one as its text");
}

/// Automatic replies answer at once while the mailbox takes minutes to sync: they don't wait
/// behind it (File › Info said "Checking with the server…" all the while).
#[test]
fn automatic_replies_and_sending_go_while_the_mailbox_syncs() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), true, "2024-05-06T09:00:00Z");
    d.slow_sync = Some(Duration::from_secs(30));
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-ews-oof-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut pool = crate::worker::Pool::new(Store::open(&dir).unwrap(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "syncing", |e| matches!(e, Event::Folders { .. }));
    let asked = Instant::now();
    pool.submit(Job::GetVacation { account: "a1".into() });
    until(&pool, "replies read", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if !v.enabled));
    assert!(asked.elapsed() < Duration::from_secs(10), "waited {:?}", asked.elapsed());
    // A reply goes at once too.
    let reply = b"From: Riley <riley@contoso.example>\r\nTo: Zoe Park <zoe@contoso.example>\r\nSubject: Re: Storyboard\r\nIn-Reply-To: <m1@x>\r\n\r\nThanks.\r\n";
    let asked = Instant::now();
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 7,
        raw: reply.to_vec(),
        from: "riley@contoso.example".into(),
        recipients: vec!["zoe@contoso.example".into()],
        sent_folder: None,
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    assert!(asked.elapsed() < Duration::from_secs(10), "waited {:?}", asked.elapsed());
    assert!(server.data.lock().unwrap().sent.iter().any(|m| String::from_utf8_lossy(m).contains("Re: Storyboard")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Flag a message while a slow full sync runs, then shut the pool down: the flag is in the
/// cache and the journal straight away, and the next session delivers it to the server.
#[test]
fn a_flag_set_mid_sync_is_not_lost() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Projects", None, None, "IPF.Note");
    d.folder("Archive 2024", None, None, "IPF.Note");
    let id = d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-ews-changes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let account = AccountConfig {
        id: "a1".into(),
        name: "Riley".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    let start = |store: &Store| {
        let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
        pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
        pool
    };
    let mut pool = start(&store);
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();

    // Slow the server down, start a full sync, flag the message during it.
    data.lock().unwrap().hold = Some(Duration::from_secs(2));
    pool.submit(Job::SyncAll { account: "a1".into() });
    std::thread::sleep(Duration::from_millis(300));
    let op = Op::SetFlag { keys: vec![key.clone()], flag: Flag::Flagged, on: true, all: false };
    pool.submit(Job::Apply { account: "a1".into(), op: op.clone() });
    let flagged = || store.load_folder("a1", "INBOX").unwrap().messages.iter().any(|m| m.key == key && m.flags.flagged);
    // Written by the edit writer at once, not after the sync (which is held for seconds).
    let end = std::time::Instant::now() + Duration::from_secs(1);
    while !(flagged() && store.load_ops("a1").unwrap() == [op.clone()]) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(flagged(), "cache updated at once");
    assert_eq!(store.load_ops("a1").unwrap(), [op], "journaled at once");
    // Shut down mid-sync; a fresh pool must push the flag and keep showing it.
    drop(pool);
    data.lock().unwrap().hold = None;
    std::thread::sleep(Duration::from_millis(2500));
    let pool = start(&store);
    until(&pool, "online again", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let on_server = || data.lock().unwrap().items.iter().any(|i| i.id == id && i.flagged);
    let end = Instant::now() + Duration::from_secs(20);
    while !on_server() || !store.load_ops("a1").unwrap().is_empty() {
        assert!(Instant::now() < end, "the flag never arrived on the server");
        let _ = pool.wait(Duration::from_millis(100));
    }
    assert!(flagged(), "the later syncs kept the flag locally");
    drop(pool);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Mail sent and automatic replies asked for while a big mailbox's first sync is still going
/// go at once.
#[test]
fn sending_and_automatic_replies_dont_wait_for_a_long_sync() {
    let mut d = Data { hold: Some(Duration::from_secs(4)), ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    d.folder("Projects", None, None, "IPF.Note");
    d.folder("Archive 2024", None, None, "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-ews-busy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store, Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        name: "Riley".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    // The folders are listed; their messages take 4 s a folder from here.
    until(&pool, "folders", |e| matches!(e, Event::Folders { .. }));
    let raw = b"From: riley@contoso.example\r\nTo: zoe@contoso.example\r\nSubject: Quick answer\r\nMessage-ID: <q1@x>\r\n\r\nYes.\r\n".to_vec();
    let asked = Instant::now();
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 7,
        raw,
        from: "riley@contoso.example".into(),
        recipients: vec!["zoe@contoso.example".into()],
        sent_folder: Some("Sent Items".into()),
    });
    pool.submit(Job::GetVacation { account: "a1".into() });
    let (mut sent, mut replies) = (None, None);
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end && (sent.is_none() || replies.is_none()) {
        match pool.wait(Duration::from_millis(50)) {
            Some(Event::Sent { id: 7, .. }) => sent = Some(asked.elapsed()),
            Some(Event::SendFailed { error, .. }) => panic!("send failed: {error}"),
            Some(Event::Vacation { vacation: Some(_), .. }) => replies = Some(asked.elapsed()),
            _ => {}
        }
    }
    let (sent, replies) = (sent.expect("sent"), replies.expect("replies read"));
    assert!(sent < Duration::from_secs(3), "the message went in {sent:?}, behind the sync");
    assert!(replies < Duration::from_secs(3), "the replies came in {replies:?}, behind the sync");
    assert_eq!(data.lock().unwrap().sent.len(), 1, "sent once");
    // Several at once, and the replies changed meanwhile: each goes once, in order.
    for (id, subject) in [(8u64, "Second"), (9, "Third"), (10, "Fourth")] {
        pool.submit(Job::Send {
            options: Default::default(),
            account: "a1".into(),
            id,
            raw: format!("From: riley@contoso.example\r\nTo: zoe@contoso.example\r\nSubject: {subject}\r\nMessage-ID: <{id}@x>\r\n\r\nx\r\n")
                .into_bytes(),
            from: "riley@contoso.example".into(),
            recipients: vec!["zoe@contoso.example".into()],
            sent_folder: Some("Sent Items".into()),
        });
    }
    let away = quatrelle_model::job::Vacation { enabled: true, text: "Away".into(), ..Default::default() };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: away.clone() });
    let asked = Instant::now();
    let mut done: Vec<u64> = Vec::new();
    let mut set = false;
    while asked.elapsed() < Duration::from_secs(30) && (done.len() < 3 || !set) {
        match pool.wait(Duration::from_millis(50)) {
            Some(Event::Sent { id, .. }) => done.push(id),
            Some(Event::SendFailed { error, .. }) => panic!("send failed: {error}"),
            Some(Event::Vacation { vacation: Some(v), error: None, .. }) if v == away => set = true,
            Some(Event::Vacation { error: Some(e), .. }) => panic!("replies: {e}"),
            _ => {}
        }
    }
    assert_eq!(done, [8, 9, 10]);
    assert!(set && asked.elapsed() < Duration::from_secs(4), "{:?}", asked.elapsed());
    let subjects: Vec<String> = data.lock().unwrap().sent.iter().map(|r| quatrelle_mime::parse(r).map(|p| p.subject).unwrap_or_default()).collect();
    assert_eq!(subjects, ["Quick answer", "Second", "Third", "Fourth"]);
    // The sync carries on, and finishes (each folder 4 s, Sent Items read again once however
    // many went).
    let end = Instant::now() + Duration::from_secs(60);
    while !matches!(pool.wait(Duration::from_millis(100)), Some(Event::Status { status: SyncStatus::Online { .. }, .. })) {
        assert!(Instant::now() < end, "the sync never finished");
    }
    assert_eq!(data.lock().unwrap().sent.len(), 4, "not sent again");
    // Removing the account stops both connections.
    pool.submit(Job::Remove { account: "a1".into() });
    pool.submit(Job::GetVacation { account: "a1".into() });
    until(&pool, "offline answer", |e| matches!(e, Event::Vacation { error: Some(_), .. }));
    let _ = std::fs::remove_dir_all(&dir);
}

/// After a message is sent, a thread asks the main connection to read Sent Items again a moment
/// later (`SENT_SOON`, `SENT_LATER`). A stopped account's later look ends with its connection:
/// it kept the main thread, and its writes, alive up to `SENT_LATER` after.
#[test]
fn a_stopped_accounts_later_look_at_sent_items_ends_with_it() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let sent_box = d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    let server = serve(d);
    let data = server.data.clone();
    let reads = move || {
        let d = data.lock().unwrap();
        d.found_in.iter().filter(|(f, _, _)| *f == sent_box).count() + d.synced.iter().filter(|f| **f == sent_box).count()
    };
    let store = crate::fake::tests_store("ews-sent-later");
    let mut pool = crate::worker::Pool::new(store, Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let before = reads();
    // Taken before the send: the later looks are counted from it, not from the wait for them.
    let sending = Instant::now();
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 7,
        raw: b"From: riley@contoso.example\r\nTo: zoe@contoso.example\r\nSubject: Later\r\nMessage-ID: <l1@x>\r\n\r\nx\r\n".to_vec(),
        from: "riley@contoso.example".into(),
        recipients: vec!["zoe@contoso.example".into()],
        sent_folder: Some("Sent Items".into()),
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    // The look made at once, then the account's end, before the later ones (2 s and 6 s here).
    eventually("the first look at Sent Items", || reads() > before);
    std::thread::sleep(Duration::from_millis(300));
    let at_stop = reads();
    pool.shutdown_and_wait();
    let took = sending.elapsed();
    assert!(took < Duration::from_secs(4), "the account's threads ended {took:?} after the send, with the later look at 6 s");
    assert_eq!(reads(), at_stop, "Sent Items was read again after the account was stopped");
}

#[test]
fn basic_sign_in_when_that_is_what_the_server_offers() {
    let mut d = Data { basic: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    assert_eq!(c.mailboxes().unwrap().0.len(), 1);
    assert!(matches!(crate::ews::Client::connect(&server.url, "x", "y", "e"), Err(crate::NetError::Auth(_))));
}

/// For looking at the app against an Exchange server whose mailbox was made in Dutch, with
/// a shared mailbox mapped to it, on 127.0.0.1:8085 without TLS (`CONTOSO\riley`, password
/// `pw`): add the account with `"ews": "http://127.0.0.1:8085/EWS/Exchange.asmx"`.
/// Run: `cargo test -p quatrelle-net serve_ews_for_the_app -- --ignored`.
#[test]
#[ignore]
fn serve_ews_for_the_app() {
    let mut d = Data::default();
    let inbox = d.folder("Postvak IN", None, Some("inbox"), "IPF.Note");
    d.folder("Concepten", None, Some("drafts"), "IPF.Note");
    d.folder("Verzonden items", None, Some("sentitems"), "IPF.Note");
    d.folder("Verwijderde items", None, Some("deleteditems"), "IPF.Note");
    d.folder("Ongewenste e-mail", None, Some("junkemail"), "IPF.Note");
    d.folder("Postvak UIT", None, Some("outbox"), "IPF.Note");
    d.folder("Afgehandeld", None, None, "IPF.Note");
    d.deliver(&inbox, &mail("Weekly report", "o1"), false, "2026-10-19T08:00:00Z");
    d.deliver(&inbox, &mail("Re: Weekly report", "o2"), false, "2026-10-19T09:00:00Z");
    // `QUATRELLE_FAKE_COUNT`: that many older ones in Afgehandeld ("Message 1" the oldest,
    // each body `needle-<n>`), for more mail than is kept (gap #7).
    let count: u32 = std::env::var("QUATRELLE_FAKE_COUNT").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let done = d.by_name("Afgehandeld").map(|f| f.id.clone()).unwrap_or_default();
    for n in 1..=count.min(20_000) {
        let raw = format!(
            "From: Zoe Park <zoe@contoso.example>\r\nTo: riley@contoso.example\r\nSubject: Message {n}\r\nMessage-ID: <old{n}@x>\r\n\r\nOld body needle-{n}.\r\n"
        );
        let at = format!("2025-01-{:02}T{:02}:{:02}:00Z", 1 + n / 1440, n / 60 % 24, n % 60);
        d.deliver(&done, raw.as_bytes(), n % 7 != 0, &at);
    }
    let shared = d.shared_mailbox(SharedBox {
        address: "test@contoso.example".into(),
        name: "Test Grommunio".into(),
        automap: true,
        legacy: false,
        granted: true,
    });
    d.deliver(&shared, &mail("For the team", "s1"), false, "2026-10-19T10:00:00Z");
    // A Teams meeting today, its join link in the HTML body as Teams writes it, and the shared
    // mailbox's calendar with an event of its own.
    let agenda = d.folder("Agenda", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contactpersonen", None, Some("contacts"), "IPF.Contact");
    let teams = parse(
        "<t:CalendarItem><t:Subject>Weekly sync</t:Subject><t:Body BodyType=\"HTML\">&lt;html&gt;&lt;body&gt;&lt;p&gt;Agenda: the release.&lt;/p&gt;             &lt;div&gt;________________________________________________________________________________&lt;/div&gt;             &lt;div&gt;&lt;span style=\"font-size:24px\"&gt;Microsoft Teams &lt;a href=\"https://aka.ms/JoinTeamsMeeting\"&gt;Need help?&lt;/a&gt;&lt;/span&gt;&lt;/div&gt;             &lt;div&gt;&lt;a href=\"https://teams.microsoft.com/l/meetup-join/19%3ameeting_NjA3%40thread.v2/0?context=%7b%22Tid%22%3a%22c1%22%7d\"&gt;             &lt;span style=\"font-size:21px\"&gt;Join the meeting now&lt;/span&gt;&lt;/a&gt;&lt;/div&gt;&lt;div&gt;Meeting ID: 366 254 181 924&lt;/div&gt;             &lt;div&gt;Passcode: Ab3cD9&lt;/div&gt;&lt;/body&gt;&lt;/html&gt;</t:Body>             <t:Start>2026-10-20T13:00:00Z</t:Start><t:End>2026-10-20T13:30:00Z</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent>             <t:Location>Microsoft Teams Meeting</t:Location><t:UID>weekly-sync-1</t:UID></t:CalendarItem>",
    );
    d.pim.push(("E1".into(), agenda.clone(), teams.kids[0].clone()));
    let shared_cal = d.id("S");
    d.folders.push(Fo {
        id: shared_cal.clone(),
        name: "Agenda".into(),
        parent: String::new(),
        class: "IPF.Appointment".into(),
        known: Some("calendar".into()),
        owner: "test@contoso.example".into(),
    });
    let team = parse(
        "<t:CalendarItem><t:Subject>Team planning</t:Subject><t:Start>2026-10-20T09:00:00Z</t:Start><t:End>2026-10-20T10:00:00Z</t:End>             <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>team-plan-1</t:UID></t:CalendarItem>",
    );
    d.pim.push(("T1".into(), shared_cal, team.kids[0].clone()));
    // Issue #1: a Google Calendar invitation, its body as Exchange gives it as text (each
    // link written `label<url>`), long links and all.
    let tok = "AKUaPmZ3cDk0bWtnZ2I5NjBhYmRlZjEyMzQ1Njc4OTBhYmNkZWYxMjM0NTY3ODkwYWJjZGVm";
    let eid = "NnQ5MWVxZzdhY2JkMWU0ZXJnaGtnOHFwdmEgc3R1ZGlvQGNvbnRvc28uZXhhbXBsZQ";
    let mut invite = String::from(
        "Join with Google Meet – You have been invited by ana@studio.example to attend an event named Design review on Wednesday 21 Oct 2026 14:00 – 15:00 (Eastern European Time).\n\n\
         <https://meet.google.com/abc-defg-hij>\nJoin with Google Meet\n\nMeeting link\nmeet.google.com/abc-defg-hij<https://meet.google.com/abc-defg-hij?hs=224>\n\
         Join by phone\n(US) +1 555-0100<tel:+1-555-0100%3B618021784%23>\nPIN: 618 021 784#\n\nMore phone numbers<https://tel.meet/abc-defg-hij?pin=6180217840000&hs=1>\n\n\n\
         When\nWednesday 21 Oct 2026 14:00 – 15:00 (Eastern European Time)\nGuests\nAna <mailto:ana@studio.example>\nRiley <mailto:riley@contoso.example>\nView all guest info<https://calendar.google.com/calendar/event?action=VIEW&eid=",
    );
    invite.push_str(&format!("{eid}&tok={tok}&ctz=Europe%2FAmsterdam&hl=en&es=0>\n\nReply for riley@contoso.example\n"));
    for (label, rst) in [("Yes", 1), ("No", 2), ("Maybe", 3)] {
        invite.push_str(&format!(
            "{label}\n\n<https://calendar.google.com/calendar/event?action=RESPOND&eid={eid}&rst={rst}&tok={tok}&ctz=Europe%2FAmsterdam&hl=en&es=0>\n"
        ));
    }
    invite.push_str(&format!(
        "More options\n\n<https://calendar.google.com/calendar/event?action=VIEW&eid={eid}&tok={tok}&ctz=Europe%2FAmsterdam&hl=en&es=0>\n\n\n\n\
         Sent by Google Calendar<https://calendar.google.com/calendar/>\n\nYou are receiving this email because you are an attendee on the event.\n\n\
         Forwarding this invitation could allow any recipient to send a response to the organizer, be added to the guest list, invite others regardless of their own invitation status, or modify your RSVP. Learn more<https://support.google.com/calendar/answer/37135#forwarding>\n"
    ));
    let xml = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let google = parse(&format!(
        "<t:CalendarItem><t:Subject>Invitation: Design review @ Wed 21 Oct 2026 14:00 - 15:00 (EET)</t:Subject><t:Body BodyType=\"Text\">{}</t:Body>\
         <t:Start>2026-10-21T12:00:00Z</t:Start><t:End>2026-10-21T13:00:00Z</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent>\
         <t:Location>https://meet.google.com/abc-defg-hij</t:Location><t:UID>google-invite-1</t:UID></t:CalendarItem>",
        xml(&invite)
    ));
    d.pim.push(("G1".into(), agenda, google.kids[0].clone()));
    let _server = serve_at(d, "127.0.0.1:8085");
    loop {
        std::thread::park();
    }
}

/// From a shared mailbox: Exchange is told who it's from (`t:From`), and refuses an address the
/// account may not send from, saying why.
#[test]
fn sending_from_a_shared_mailbox_tells_exchange() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    d.send_as = vec!["support@contoso.example".into()];
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-ews-sendas-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut pool = crate::worker::Pool::new(Store::open(&dir).unwrap(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "listed", |e| matches!(e, Event::Folders { .. }));
    let send = |id: u64, from: &str| Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id,
        raw: format!("From: {from}\r\nTo: zoe@contoso.example\r\nSubject: Re: Ticket {id}\r\n\r\nDone.\r\n").into_bytes(),
        from: "riley@contoso.example".into(),
        recipients: vec!["zoe@contoso.example".into()],
        sent_folder: None,
    };
    pool.submit(send(1, "Support <Support@contoso.example>"));
    until(&pool, "sent as support", |e| matches!(e, Event::Sent { id: 1, .. }));
    pool.submit(send(2, "Riley <riley@contoso.example>"));
    until(&pool, "sent as riley", |e| matches!(e, Event::Sent { id: 2, .. }));
    assert_eq!(server.data.lock().unwrap().sent_from, ["support@contoso.example", ""], "only another address is said");
    pool.submit(send(3, "sales@contoso.example"));
    let refused = until(&pool, "refused", |e| matches!(e, Event::SendFailed { id: 3, .. })).pop().unwrap();
    assert!(matches!(&refused, Event::SendFailed { error, .. } if error.contains("Send As")), "{refused:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The directory is searched by the start of a name or an address, on the second connection:
/// several people, one, or none.
#[test]
fn the_directory_is_searched_by_name() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.people = vec![
        ("Projets Reseau".into(), "reseaux@contoso.example".into()),
        ("Rémi Restout".into(), "remi.restout@contoso.example".into()),
        ("Zoe Park".into(), "zoe@contoso.example".into()),
    ];
    let server = serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-ews-gal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut pool = crate::worker::Pool::new(Store::open(&dir).unwrap(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "listed", |e| matches!(e, Event::Folders { .. }));
    let mut ask = |query: &str| {
        pool.submit(Job::SearchDirectory { account: "a1".into(), query: query.into() });
        match until(&pool, query, |e| matches!(e, Event::DirectoryPeople { query: q, .. } if q == query)).pop().unwrap() {
            Event::DirectoryPeople { people, error: None, .. } => people.into_iter().map(|p| p.address).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(ask("re"), ["reseaux@contoso.example", "remi.restout@contoso.example"]);
    assert_eq!(ask("Reseau"), ["reseaux@contoso.example"]);
    assert_eq!(ask("zoe@"), ["zoe@contoso.example"]);
    assert!(ask("nobody").is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

const EVOLUTION: &str = "Evolution/3.46.4";

/// A server that answers 403 to clients it doesn't know (it lets in `Evolution/3.46.4`): refused
/// as Quatrelle, let in naming the User-Agent the account gives, on every request, Autodiscover's
/// too; and through the worker, the account's own User-Agent on every request.
#[test]
fn a_server_that_lets_in_only_known_clients() {
    let mut d = Data { only_agent: Some(EVOLUTION.into()), ..Default::default() };
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = serve(d);
    let user = format!("{DOMAIN}\\{USER}");
    match crate::ews::Client::connect(&server.url, &user, PASSWORD, "riley@contoso.example") {
        Err(crate::NetError::Protocol(m)) => assert!(m.contains("HTTP 403"), "{m}"),
        Err(e) => panic!("refused, but as {e:?}"),
        Ok(_) => panic!("the server lets in Quatrelle"),
    }
    assert!(server.data.lock().unwrap().agents.iter().all(|a| a.starts_with("Quatrelle/")));
    let c = crate::ews::Client::connect_as(&server.url, &user, PASSWORD, "riley@contoso.example", Some(EVOLUTION)).unwrap();
    assert_eq!(c.mailboxes().unwrap().0.len(), 1);
    assert_eq!(
        crate::ews::autodiscover_as("riley@contoso.example", &user, PASSWORD, Some(&server.url), Some(EVOLUTION), &trusting(&["127.0.0.1"])).unwrap(),
        server.url
    );
    {
        let d = server.data.lock().unwrap();
        let after: Vec<&String> = d.agents.iter().skip_while(|a| a.starts_with("Quatrelle/")).collect();
        assert!(!after.is_empty() && after.iter().all(|a| *a == EVOLUTION), "{after:?}");
    }
    // What can't go in a header is never sent: Quatrelle's own name instead.
    for bad in ["", "   ", "Evil\r\nX-Injected: 1", "tab\tbed", "émoji 📧"] {
        assert_eq!(quatrelle_model::user_agent(bad), None, "{bad:?}");
    }
    assert_eq!(quatrelle_model::user_agent(&"x".repeat(257)), None);
    assert_eq!(quatrelle_model::user_agent("  Evolution/3.46.4 (Linux)  ").as_deref(), Some("Evolution/3.46.4 (Linux)"));

    // Through the worker: the account's own User-Agent, from the start.
    server.data.lock().unwrap().agents.clear();
    let dir = std::env::temp_dir().join(format!("quatrelle-ews-agent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut pool = crate::worker::Pool::new(Store::open(&dir).unwrap(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: user.clone(),
        ews: Some(server.url.clone()),
        user_agent: Some(EVOLUTION.into()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "listed", |e| matches!(e, Event::Folders { .. }));
    assert!(server.data.lock().unwrap().agents.iter().all(|a| a == EVOLUTION));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The unread count the pool reports for the Inbox of an Exchange account, after a message is
/// read here and a draft saved, never goes back up (adapted from the origin's 022e5770): the
/// engine keeps the count it made when a report is "as before" (`Event::Folders`), and takes a
/// count that changed as news.
#[test]
fn the_exchange_inbox_count_reported_after_a_read_mark_and_a_draft_never_goes_back_up() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Drafts", None, Some("drafts"), "IPF.Note");
    for n in 1..=3 {
        d.deliver(&inbox, &mail(&format!("Mail {n}"), &format!("m{n}")), false, &format!("2024-05-0{n}T09:00:00Z"));
    }
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-counts-read-and-draft");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let counts = |events: &[Event]| -> Vec<u32> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Folders { folders, .. } => folders.iter().find(|f| f.path == "INBOX").map(|f| f.unread),
                _ => None,
            })
            .collect()
    };
    let first = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    let read = Op::SetFlag { keys: vec![first], flag: Flag::Seen, on: true, all: false };
    store.add_op("a1", read.clone()).unwrap();
    store.apply_op("a1", &read).unwrap();
    pool.submit(Job::Apply { account: "a1".into(), op: read });
    let draft = b"From: riley@contoso.example\r\nSubject: Plans\r\nMessage-ID: <d1@x>\r\n\r\nhi\r\n".to_vec();
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: draft, folder: "Drafts".into(), replaces: None });
    // The fake saves the draft read too: count the Inbox only, or a read mark and a draft that both
    // land between two looks make 2 at once and never 1.
    eventually("the message read on the server", || data.lock().unwrap().items.iter().filter(|i| i.folder == inbox && i.read).count() == 1);
    let mut seen = Vec::new();
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            seen.push(e);
        }
    }
    let counts = counts(&seen);
    assert!(counts.windows(2).all(|w| w[1] <= w[0]), "the count went back up: {counts:?}");
    drop(pool);
}

/// An Exchange account behind NTLM whose answers, including the 401 challenge, come in
/// seven-byte chunks: FindFolder and the folder sync still arrive on the one signed-in
/// connection, with no error.
#[test]
fn ntlm_answers_in_small_chunks_still_sync() {
    let mut d = Data { chunked: true, ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Chunked", "m1"), false, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-chunked");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(!seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::Error { .. } | SyncStatus::NeedsPassword { .. }, .. })), "{seen:?}");
    eventually("the chunked Inbox", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Chunked")));
    let (connections, handshakes) = {
        let d = server.data.lock().unwrap();
        (d.connections, d.handshakes)
    };
    assert_eq!(connections, handshakes, "each connection signed in once, not once per request");
    assert!(connections <= 2, "the account's two connections at most: {connections}");
}
