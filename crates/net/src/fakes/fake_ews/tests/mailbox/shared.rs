// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Shared mailboxes on Exchange: opened by themselves or by hand, their calendar read with them,
//! kept as Cached Exchange Mode keeps them unless read online.

use super::*;

/// Issue #1: a shared mailbox's calendar never showed (only calendars opened by hand were
/// read), and every account's own calendar was "Calendar" whatever the server called it.
/// The shared mailbox's calendar is read with its mail, named after it, editable as its
/// rights say; one without a calendar for the account is passed over quietly; the account's
/// own calendar and contacts keep the server's names.
#[test]
fn a_shared_mailboxs_calendar_is_read_with_it() {
    let mut d = Data::default();
    d.folder("Postvak IN", None, Some("inbox"), "IPF.Note");
    d.folder("Agenda", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contactpersonen", None, Some("contacts"), "IPF.Contact");
    d.shared_mailbox(SharedBox { address: "sales@contoso.example".into(), name: "Sales".into(), automap: true, legacy: false, granted: true });
    d.shared_mailbox(SharedBox { address: "boss@contoso.example".into(), name: "Boss".into(), automap: true, legacy: false, granted: false });
    let cal = d.id("S");
    d.folders.push(Fo {
        id: cal.clone(),
        name: "Calendar".into(),
        parent: String::new(),
        class: "IPF.Appointment".into(),
        known: Some("calendar".into()),
        owner: "sales@contoso.example".into(),
    });
    let plan = parse(
        "<t:CalendarItem><t:Subject>Team planning</t:Subject><t:Start>2026-10-20T09:00:00Z</t:Start><t:End>2026-10-20T10:00:00Z</t:End>             <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>team-plan-1</t:UID></t:CalendarItem>",
    );
    d.pim.push(("T1".into(), cal, plan.kids[0].clone()));
    // A Teams meeting in the account's own calendar, its join link longer than a text line.
    let agenda = d.folders.iter().find(|f| f.name == "Agenda").map(|f| f.id.clone()).unwrap();
    let long = format!("https://teams.microsoft.com/l/meetup-join/19%3ameeting_{}%40thread.v2/0?context=%7b%22Tid%22%7d", "Nj".repeat(300));
    let teams = parse(&format!(
        "<t:CalendarItem><t:Subject>Sync</t:Subject><t:Body BodyType=\"HTML\">&lt;p&gt;Hi&lt;/p&gt;&lt;a href=\"{}\"&gt;Join the meeting now&lt;/a&gt;</t:Body>             <t:Start>2026-10-20T13:00:00Z</t:Start><t:End>2026-10-20T13:30:00Z</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>sync-1</t:UID></t:CalendarItem>",
        long.replace('&', "&amp;amp;")
    ));
    d.pim.push(("M1".into(), agenda, teams.kids[0].clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    crate::ews::list_folders(&c, &mut crate::jmap::State::on_its_own(), "a1").unwrap();
    // A second sync: the first one only lists the others' calendars (see above).
    let pim = quatrelle_model::pim::Pim {
        calendars: vec![quatrelle_model::pim::CalendarInfo { id: "shared:sales@contoso.example".into(), ..Default::default() }],
        ..Default::default()
    };
    let out = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    let cals = out.calendars.clone().unwrap();
    let names: Vec<(&str, &str)> = cals.iter().map(|c| (c.id.as_str(), c.name.as_str())).collect();
    assert_eq!(names, [(crate::ews_pim::CALENDAR, "Agenda"), ("shared:sales@contoso.example", "Sales")], "{names:?}");
    assert!(out.events.iter().any(|e| e.calendar == "shared:sales@contoso.example" && e.event.summary == "Team planning"));
    assert!(out.errors.is_empty(), "the boss's calendar is passed over quietly: {:?}", out.errors);
    assert_eq!(out.books.as_ref().unwrap()[0].name, "Contactpersonen");
    let sync = out.events.iter().find(|e| e.event.summary == "Sync").unwrap();
    assert_eq!(sync.event.join_link().as_deref(), Some(long.as_str()), "the whole join link");
}

/// Shared mailboxes (issue #1): those the server maps to the account open by themselves, one
/// named by its Exchange address only is looked up, one added by hand opens too; each under
/// a folder of its own, routed to it, its Outbox left out, its Inbox not the account's. One
/// without access, and the account's online archive, don't.
#[test]
fn shared_mailboxes_open_by_themselves_or_by_hand() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Sales", None, None, "IPF.Note");
    d.deliver(&inbox, &mail("Own", "o1"), false, "2026-10-19T08:00:00Z");
    let box_ = |address: &str, name: &str, automap: bool, legacy: bool, granted: bool| SharedBox {
        address: address.into(),
        name: name.into(),
        automap,
        legacy,
        granted,
    };
    let sales = d.shared_mailbox(box_("sales@contoso.example", "Sales", true, false, true));
    let quotes = d.shared_folder("sales@contoso.example", "Quotes", &sales);
    d.deliver(&sales, &mail("Order 17", "s1"), false, "2026-10-19T09:00:00Z");
    d.deliver(&quotes, &mail("Quote 4", "s2"), true, "2026-10-19T09:30:00Z");
    d.shared_mailbox(box_("support@contoso.example", "Support", true, true, true));
    d.shared_mailbox(box_("boss@contoso.example", "Boss", true, false, false));
    let team = d.shared_mailbox(box_("team@contoso.example", "Team", false, false, true));
    d.deliver(&team, &mail("Standup", "t1"), false, "2026-10-19T10:00:00Z");
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    c.set_shared(&["team@contoso.example".to_string(), "riley@contoso.example".to_string()]);
    let mut st = crate::jmap::State::on_its_own();
    let folders = crate::ews::list_folders(&c, &mut st, "a1").unwrap().folders;
    let paths: Vec<&str> = folders.iter().map(|f| f.path.as_str()).collect();
    // Sales collides with the account's own folder: named with its address.
    let sales_top = "Sales (sales@contoso.example)";
    for want in ["INBOX", "Sales", sales_top, &format!("{sales_top}/Inbox"), &format!("{sales_top}/Inbox/Quotes"), "Support/Inbox", "Team/Inbox"] {
        assert!(paths.contains(&want), "{want} in {paths:?}");
    }
    assert!(!paths.iter().any(|p| p.contains("Boss") || p.contains("Archive") || p.ends_with("Outbox")), "{paths:?}");
    assert!(!paths.iter().any(|p| p.contains("riley@")), "the account's own mailbox isn't a shared one");
    assert_eq!(folders.iter().filter(|f| f.role == quatrelle_model::FolderRole::Inbox).count(), 1, "only the account's own Inbox is its Inbox");
    // Each shared mailbox is a mailbox of its own (issue #1: it showed as one of the
    // account's folders): its folders say whose they are, and what each is there.
    let folder = |path: &str| folders.iter().find(|f| f.path == path).unwrap();
    let top = folder(sales_top);
    assert_eq!((top.mailbox.as_deref(), top.depth()), (Some("sales@contoso.example"), 0));
    let shared_inbox = folder(&format!("{sales_top}/Inbox"));
    assert_eq!(shared_inbox.mailbox.as_deref(), Some("sales@contoso.example"));
    assert_eq!((shared_inbox.role, shared_inbox.mailbox_role), (quatrelle_model::FolderRole::Other, quatrelle_model::FolderRole::Inbox));
    assert!(shared_inbox.is_fixed() && top.is_fixed(), "a shared mailbox's top folder and Inbox can't be renamed or deleted");
    let quotes = folder(&format!("{sales_top}/Inbox/Quotes"));
    assert_eq!((quotes.mailbox.as_deref(), quotes.mailbox_role), (Some("sales@contoso.example"), quatrelle_model::FolderRole::Other));
    assert!(!quotes.is_fixed());
    assert_eq!(folder("Team/Inbox").mailbox.as_deref(), Some("team@contoso.example"));
    assert!(folder("INBOX").mailbox.is_none() && folder("Sales").mailbox.is_none(), "the account's own folders are its own");
    // Shown after the account's own folders, each mailbox together, its Inbox first.
    let mut sorted = folders.clone();
    quatrelle_model::sort_folders(&mut sorted);
    let order: Vec<&str> = sorted.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        order,
        [
            "INBOX",
            "Sales",
            sales_top,
            &format!("{sales_top}/Inbox"),
            &format!("{sales_top}/Inbox/Quotes"),
            "Support",
            "Support/Inbox",
            "Team",
            "Team/Inbox"
        ],
    );
    // Their mail syncs as any folder's.
    let store = crate::fake::tests_store("shared-mailboxes");
    let r = crate::ews::sync_folder(&c, &mut st, &store, "a1", &format!("{sales_top}/Inbox"), &crate::sync::SyncOptions::default()).unwrap();
    assert_eq!(r.new, 1);
    assert_eq!(store.load_folder("a1", &format!("{sales_top}/Inbox")).unwrap().messages[0].subject, "Order 17");
    crate::ews::sync_folder(&c, &mut st, &store, "a1", "Team/Inbox", &crate::sync::SyncOptions::default()).unwrap();
    assert_eq!(store.load_folder("a1", "Team/Inbox").unwrap().messages[0].subject, "Standup");
    let anchors = server.data.lock().unwrap().anchors.clone();
    assert!(anchors.iter().any(|a| a == "sales@contoso.example") && anchors.iter().any(|a| a == "team@contoso.example"), "{anchors:?}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A shared mailbox, as Outlook's Cached Exchange Mode keeps one: on this computer like the
/// account's own mail, unless the account doesn't keep them ("Download shared folders" off);
/// then it isn't walked, what was kept of it beyond what an opened folder shows is let go,
/// and a folder of it is listed when it's opened.
#[test]
fn shared_mailboxes_are_kept_unless_read_online() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Own", "o1"), false, "2026-10-19T08:00:00Z");
    let sales =
        d.shared_mailbox(SharedBox { address: "sales@contoso.example".into(), name: "Sales".into(), automap: true, legacy: false, granted: true });
    for i in 0..40 {
        d.deliver(&sales, &mail(&format!("Order {i}"), &format!("s{i}")), false, &format!("2026-10-{:02}T09:{:02}:00Z", 1 + i % 18, i));
    }
    let server = serve(d);
    let store = crate::fake::tests_store("ews-shared-online");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let path = store.load_folders("a1").unwrap().into_iter().find(|f| f.mailbox.is_some() && f.path.ends_with("/Inbox")).map(|f| f.path).unwrap();
    let kept = |path: &str| store.load_folder("a1", path).map(|f| f.messages.len()).unwrap_or(0);
    assert_eq!(kept(&path), 40, "kept like the account's own mail");
    // Not kept: let go, then listed when opened (its newest few).
    pool.submit(Job::Start { account: AccountConfig { shared_online: true, ..account }, password: Some(Secret::from(PASSWORD)) });
    eventually("let go", || kept(&path) == 0);
    pool.submit(Job::SyncFolder { account: "a1".into(), folder: path.clone() });
    eventually("listed when opened", || kept(&path) == crate::worker::ONLINE_WINDOW);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A shared mailbox added by hand that can't be opened says why, as a reason the window says in
/// its own words, the same on Exchange and on grommunio (each with its own code for a mailbox no
/// one has): no Full Access to it (refused, or nothing of it comes back), no such mailbox, or
/// anything else. One the server maps to the account by itself wasn't asked for: not said.
#[test]
fn a_shared_mailbox_that_cant_be_opened_says_why() {
    use quatrelle_model::job::SharedRefusal::{NoAccess, NotFound, Unknown};
    let [sales, boss, team, nobody, busy, hr] = ["sales", "boss", "team", "nobody", "busy", "hr"].map(|who| format!("{who}@contoso.example"));
    for grommunio in [Grommunio::default(), Grommunio::all()] {
        let mut d = Data { grommunio: grommunio.clone(), ..Default::default() };
        d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let box_ = |address: &str, automap: bool, granted: bool| SharedBox {
            address: address.into(),
            name: address.into(),
            automap,
            legacy: false,
            granted,
        };
        for (who, automap, granted) in [(&sales, false, true), (&boss, false, false), (&team, false, true), (&busy, false, true), (&hr, true, false)]
        {
            d.shared_mailbox(box_(who, automap, granted));
        }
        d.zones.emptied.push(team.clone());
        d.zones.shared_codes.push((busy.clone(), "ErrorMailboxStoreUnavailable".into()));
        let server = serve(d);
        let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
        c.set_shared(&[sales.clone(), boss.clone(), team.clone(), nobody.clone(), busy.clone()]);
        let listed = crate::ews::list_folders(&c, &mut crate::jmap::State::on_its_own(), "a1").unwrap();
        assert_eq!(
            listed.refused,
            [(boss.clone(), NoAccess), (team.clone(), NoAccess), (nobody.clone(), NotFound), (busy.clone(), Unknown)],
            "{grommunio:?}"
        );
        assert!(listed.folders.iter().any(|f| f.mailbox.as_deref() == Some(sales.as_str())), "the others still open");
    }
}

/// The worker says it after each listing of an account with shared mailboxes added, for Account
/// settings to show: those it couldn't open, and why.
#[test]
fn the_worker_says_which_shared_mailboxes_couldnt_be_opened() {
    use quatrelle_model::job::SharedRefusal::{NoAccess, NotFound};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.shared_mailbox(SharedBox { address: "boss@contoso.example".into(), name: "Boss".into(), automap: false, legacy: false, granted: false });
    let server = serve(d);
    let store = crate::fake::tests_store("ews-shared-refused");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        shared_mailboxes: vec!["boss@contoso.example".into(), "nobody@contoso.example".into()],
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    let seen = until(&pool, "the refusals said", |e| matches!(e, Event::SharedRefused { .. }));
    let said = seen.last().cloned();
    let want = vec![("boss@contoso.example".to_string(), NoAccess), ("nobody@contoso.example".to_string(), NotFound)];
    assert_eq!(said, Some(Event::SharedRefused { account: "a1".into(), refused: want }));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Gap 13: another mailbox's folders the account may not read (not shared with it, or its root
/// shared as "folder visible" alone) are left out of the list, those on the way to one it may
/// read kept as mere steps, never read. grommunio lists them all: each was read at every sync
/// and refused (some 230 refusals a sync on a real mailbox), and showed as empty folders. A
/// server that doesn't give the rights keeps them all, as before.
#[test]
fn another_mailboxs_folders_it_may_not_read_are_left_out() {
    const SUPPORT: &str = "support@contoso.example";
    for grommunio in [Grommunio::default(), Grommunio::all()] {
        let mut d = Data { grommunio: grommunio.clone(), ..Default::default() };
        d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let inbox = d.shared_mailbox(SharedBox { address: SUPPORT.into(), name: "Support".into(), automap: true, legacy: false, granted: true });
        let root = d.folders.iter().find(|f| f.owner == SUPPORT && f.known.as_deref() == Some("msgfolderroot")).map(|f| f.id.clone()).unwrap();
        let deleted = d.shared_folder(SUPPORT, "Deleted Items", &root);
        if let Some(f) = d.folders.iter_mut().find(|f| f.id == deleted) {
            f.known = Some("deleteditems".into());
        }
        let team = d.shared_folder(SUPPORT, "Team", &root);
        let reports = d.shared_folder(SUPPORT, "Reports", &team);
        let private = d.shared_folder(SUPPORT, "Private", &root);
        let old = d.shared_folder(SUPPORT, "Old", &private);
        d.deliver(&inbox, &mail("Ticket", "s1"), false, "2026-10-19T09:00:00Z");
        d.deliver(&reports, &mail("Weekly", "s2"), false, "2026-10-19T09:30:00Z");
        d.deliver(&old, &mail("Secret", "s3"), false, "2026-10-19T10:00:00Z");
        d.no_read = vec![root, deleted, team, private, old];
        let server = serve(d);
        let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
        let mut st = crate::jmap::State::on_its_own();
        let folders = crate::ews::list_folders(&c, &mut st, "a1").unwrap().folders;
        let theirs: Vec<(&str, bool)> =
            folders.iter().filter(|f| f.mailbox.as_deref() == Some(SUPPORT)).map(|f| (f.path.as_str(), f.selectable)).collect();
        let want = [("Support", false), ("Support/Inbox", true), ("Support/Team", false), ("Support/Team/Reports", true)];
        let mut got = theirs.clone();
        got.sort_unstable();
        assert_eq!(got, want, "{grommunio:?}");
        // Read as the worker reads them, the ones it may: nothing refused.
        let store = crate::fake::tests_store(&format!("ews-unreadable-{}", grommunio.lists_unreadable_folders));
        for (path, _) in theirs.iter().filter(|(_, read)| *read) {
            crate::ews::sync_folder(&c, &mut st, &store, "a1", path, &crate::sync::SyncOptions::default()).unwrap();
        }
        assert_eq!(store.load_folder("a1", "Support/Team/Reports").unwrap().messages[0].subject, "Weekly");
        assert_eq!(server.data.lock().unwrap().denied, 0, "{grommunio:?}: nothing asked that's refused");
        let _ = std::fs::remove_dir_all(store.root());

        // Without the rights said, all the server lists is kept, as before.
        server.data.lock().unwrap().rights_unsaid = true;
        let folders = crate::ews::list_folders(&c, &mut crate::jmap::State::on_its_own(), "a1").unwrap().folders;
        let theirs: Vec<&quatrelle_model::Folder> = folders.iter().filter(|f| f.mailbox.as_deref() == Some(SUPPORT)).collect();
        assert!(theirs.iter().all(|f| f.selectable), "{grommunio:?}");
        let listed = theirs.iter().any(|f| f.path == "Support/Private/Old");
        assert_eq!(listed, grommunio.lists_unreadable_folders, "{grommunio:?}: all the server lists");
    }
}

/// Gap 16: Delete in another mailbox whose Deleted Items isn't shared with the account gives the
/// mail to the server to put in that mailbox's own Deleted Items (`MoveToDeletedItems`), where its
/// owner can have it back; neither the account's Deleted Items nor deleted for good. A server
/// that refuses leaves it where it was: the change fails, and the message is read back under the
/// same key, for the window to ask; any other failure isn't that refusal. Found in review: one
/// message of a batch already moved by someone else failed the whole change, the next batches
/// unsent, and it was taken for the refusal (the mailbox's Delete for good from then on).
#[test]
fn delete_in_another_mailbox_puts_the_mail_in_its_own_deleted_items() {
    const SUPPORT: &str = "support@contoso.example";
    for grommunio in [Grommunio::default(), Grommunio::all()] {
        let mut d = Data { grommunio: grommunio.clone(), ..Default::default() };
        d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let own_trash = d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
        let inbox = d.shared_mailbox(SharedBox { address: SUPPORT.into(), name: "Support".into(), automap: false, legacy: false, granted: true });
        let root = d.folders.iter().find(|f| f.owner == SUPPORT && f.known.as_deref() == Some("msgfolderroot")).map(|f| f.id.clone()).unwrap();
        let trash = d.shared_folder(SUPPORT, "Deleted Items", &root);
        if let Some(f) = d.folders.iter_mut().find(|f| f.id == trash) {
            f.known = Some("deleteditems".into());
        }
        d.no_read = vec![root, trash.clone()];
        d.deliver(&inbox, &mail("Ticket 1", "s1"), false, "2026-10-19T09:00:00Z");
        d.deliver(&inbox, &mail("Ticket 2", "s2"), false, "2026-10-19T09:30:00Z");
        for n in 0..60 {
            d.deliver(&inbox, &mail(&format!("Batch {n}"), &format!("b{n}")), true, &format!("2026-10-18T09:{n:02}:00Z"));
        }
        let server = serve(d);
        let data = server.data.clone();
        let store = crate::fake::tests_store(&format!("ews-shared-trash-{}", grommunio.error_prefix));
        let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
        let account = AccountConfig {
            id: "a1".into(),
            email: "riley@contoso.example".into(),
            username: format!("{DOMAIN}\\{USER}"),
            ews: Some(server.url.clone()),
            shared_mailboxes: vec![SUPPORT.into()],
            ..Default::default()
        };
        pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
        let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
        let listed = seen.iter().rev().find_map(|e| match e {
            Event::Folders { folders, .. } => Some(folders.iter().map(|f| f.path.clone()).collect::<Vec<_>>()),
            _ => None,
        });
        assert!(
            listed.as_ref().is_some_and(|l| l.iter().any(|p| p == "Support/Inbox") && !l.iter().any(|p| p == "Support/Deleted Items")),
            "{listed:?}"
        );
        let key_of =
            |subject: &str| store.load_folder("a1", "Support/Inbox").ok()?.messages.iter().find(|m| m.subject == subject).map(|m| m.key.clone());
        let (first, second) = (key_of("Ticket 1").unwrap(), key_of("Ticket 2").unwrap());
        let subject_in = |folder: &str, subject: &str| {
            let d = data.lock().unwrap();
            d.items.iter().any(|i| i.folder == folder && String::from_utf8_lossy(&i.raw).contains(&format!("Subject: {subject}\r\n")))
        };

        pool.submit(Job::Apply { account: "a1".into(), op: Op::MoveToDeletedItems { keys: vec![first.clone()] } });
        eventually("in Support's own Deleted Items", || subject_in(&trash, "Ticket 1"));
        assert!(!subject_in(&own_trash, "Ticket 1") && !subject_in(&inbox, "Ticket 1"), "{grommunio:?}");
        assert!(data.lock().unwrap().recoverable.is_empty() && data.lock().unwrap().purged.is_empty(), "{grommunio:?}: not for good");
        assert!(key_of("Ticket 1").is_none(), "gone from here");

        // Two batches at once (50 a request), one message of the first moved by someone else
        // meanwhile: it's skipped, every other one goes, the second batch too, nothing refused.
        let batch: Vec<quatrelle_model::MessageKey> = (0..60).filter_map(|n| key_of(&format!("Batch {n}"))).collect();
        assert_eq!(batch.len(), 60, "{grommunio:?}");
        data.lock().unwrap().items.retain(|i| !String::from_utf8_lossy(&i.raw).contains("Subject: Batch 3\r\n"));
        pool.submit(Job::Apply { account: "a1".into(), op: Op::MoveToDeletedItems { keys: batch } });
        eventually("both batches in Support's own Deleted Items", || (0..60).filter(|n| subject_in(&trash, &format!("Batch {n}"))).count() == 59);

        // Refused: it stays, the change fails, it's read back under its key.
        data.lock().unwrap().trash_refused = vec![SUPPORT.into()];
        pool.submit(Job::Apply { account: "a1".into(), op: Op::MoveToDeletedItems { keys: vec![second.clone()] } });
        let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { .. }));
        let refusal = quatrelle_model::job::TRASH_REFUSED;
        assert!(
            matches!(seen.last(), Some(Event::OpFailed { op: Op::MoveToDeletedItems { keys }, error, .. }) if *keys == [second.clone()] && error == refusal),
            "{seen:?}"
        );
        assert!(subject_in(&inbox, "Ticket 2"), "{grommunio:?}: it stays");
        eventually("read back", || key_of("Ticket 2").as_ref() == Some(&second));
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// Gap 15: a mailbox whose root the account may not see, its Inbox alone shared (no "folder
/// visible" right on the root): Exchange and grommunio refuse its root, and the whole mailbox
/// was left out. Its Inbox is opened by its name, with the folders under it shared too, under a
/// folder named for the mailbox that isn't read; its other folders, not shared, stay out, and
/// it isn't said refused. One whose folders are all refused still is.
#[test]
fn a_mailbox_whose_inbox_alone_is_shared_opens_its_inbox() {
    const SUPPORT: &str = "support@contoso.example";
    for grommunio in [Grommunio::default(), Grommunio::all()] {
        let mut d = Data { grommunio: grommunio.clone(), ..Default::default() };
        d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let inbox = d.shared_mailbox(SharedBox { address: SUPPORT.into(), name: "Support".into(), automap: false, legacy: false, granted: true });
        let root = d.folders.iter().find(|f| f.owner == SUPPORT && f.known.as_deref() == Some("msgfolderroot")).map(|f| f.id.clone()).unwrap();
        let sent = d.shared_folder(SUPPORT, "Sent Items", &root);
        if let Some(f) = d.folders.iter_mut().find(|f| f.id == sent) {
            f.known = Some("sentitems".into());
        }
        let tickets = d.shared_folder(SUPPORT, "Tickets", &inbox);
        d.no_read = vec![root, sent.clone()];
        d.zones.shared_codes = vec![(SUPPORT.into(), "ErrorAccessDenied".into())];
        d.deliver(&inbox, &mail("Ticket", "s1"), false, "2026-10-19T09:00:00Z");
        d.deliver(&tickets, &mail("Old ticket", "s2"), false, "2026-10-19T09:30:00Z");
        d.deliver(&sent, &mail("Reply", "s3"), false, "2026-10-19T10:00:00Z");
        let server = serve(d);
        let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
        c.set_shared(&[SUPPORT.to_string()]);
        let mut st = crate::jmap::State::on_its_own();
        let listed = crate::ews::list_folders(&c, &mut st, "a1").unwrap();
        let mut theirs: Vec<(&str, bool, quatrelle_model::FolderRole)> = listed
            .folders
            .iter()
            .filter(|f| f.mailbox.as_deref() == Some(SUPPORT))
            .map(|f| (f.path.as_str(), f.selectable, f.mailbox_role))
            .collect();
        theirs.sort_unstable_by_key(|t| t.0);
        use quatrelle_model::FolderRole::{Inbox, Other};
        assert_eq!(theirs, [("Support", false, Other), ("Support/Inbox", true, Inbox), ("Support/Inbox/Tickets", true, Other)], "{grommunio:?}");
        assert!(listed.refused.is_empty() && listed.missed.shared.is_empty(), "{grommunio:?}: {:?}", listed.refused);
        let store = crate::fake::tests_store(&format!("ews-inbox-alone-{}", grommunio.error_prefix));
        for (path, subject) in [("Support/Inbox", "Ticket"), ("Support/Inbox/Tickets", "Old ticket")] {
            crate::ews::sync_folder(&c, &mut st, &store, "a1", path, &crate::sync::SyncOptions::default()).unwrap();
            assert_eq!(store.load_folder("a1", path).unwrap().messages.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), [subject]);
        }
        assert_eq!(server.data.lock().unwrap().denied, 0, "{grommunio:?}: nothing asked that's refused");
        let _ = std::fs::remove_dir_all(store.root());

        // Its Inbox no longer shared either: refused, and said so.
        server.data.lock().unwrap().no_read.push(inbox.clone());
        server.data.lock().unwrap().no_read.push(tickets.clone());
        let listed = crate::ews::list_folders(&c, &mut crate::jmap::State::on_its_own(), "a1").unwrap();
        assert!(!listed.folders.iter().any(|f| f.mailbox.as_deref() == Some(SUPPORT)), "{grommunio:?}");
        assert_eq!(listed.refused, [(SUPPORT.to_string(), quatrelle_model::job::SharedRefusal::NoAccess)], "{grommunio:?}");
    }
}
