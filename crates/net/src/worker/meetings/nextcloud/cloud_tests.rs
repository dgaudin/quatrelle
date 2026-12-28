// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the jobs on the user's Nextcloud files in the pool, over the fake server.

use quatrelle_model::job::cloud::{self, LinkId, LinkRights, MAX_TRANSFERS, PasswordChange};

use super::cloud::TOO_MANY;
use super::tests::{account, answers, pool, shows_no_secret, signed_in};
use super::*;
use crate::fake_nextcloud::{self, Data, Files, LinkRules, Share};

/// A link's password, as the user chose it.
const LINK_PASSWORD: &str = "Hq7#tVw2!mZr9Kp4@xYd";
/// Another, put in its place.
const OTHER_PASSWORD: &str = "Bn3$eRt8&uPq5Jw6%cXs";

/// The user's files: a folder with two files in it; public links allowed.
fn files() -> Data {
    let mut dav = Files::default();
    dav.folders.insert("/Documents".into());
    dav.files.insert("/Documents/plan.pdf".into(), "plan".into());
    dav.files.insert("/Documents/notes.txt".into(), "notes".into());
    Data { dav, links: LinkRules { allowed: true, ..LinkRules::default() }, ..Data::default() }
}

/// The link the fake makes first, to `path`.
fn first_link(path: &str) -> LinkId {
    let share = Share::link(100, path);
    LinkId { id: share.id, token: share.token, path: share.path }
}

/// The cloud event of `event`.
fn cloud_of(event: &Event) -> &cloud::Event {
    match event {
        Event::Cloud { event } => event,
        other => panic!("not a cloud event: {other:?}"),
    }
}

/// Why the job `event` answers failed, if it did.
fn error_of(event: &Event) -> Option<&NextcloudError> {
    match cloud_of(event) {
        cloud::Event::Listed { result, .. } => result.as_ref().err(),
        cloud::Event::Shared { result, .. } | cloud::Event::Checked { result, .. } | cloud::Event::Set { result, .. } => result.as_ref().err(),
        cloud::Event::Unshared { result, .. } => result.as_ref().err(),
        cloud::Event::Fetched { result, .. } => result.as_ref().err(),
        cloud::Event::Uploaded { result, .. } => result.as_ref().err(),
    }
}

/// A folder of this test's own in the temporary folder, empty.
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-cloud-pool-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fetch(ask: u64, account: &AccountConfig, path: &str) -> Job {
    Job::Cloud { job: cloud::Job::Fetch { ask, account: account.clone(), path: path.into() } }
}

#[test]
fn a_list_is_answered_with_its_ask() {
    let server = fake_nextcloud::serve(files());
    let account = account(&server);
    let (mut pool, _) = signed_in("cloud-list", &account);
    pool.submit(Job::Cloud { job: cloud::Job::List { ask: 3, account: account.clone(), of: cloud::Place::Folder("/Documents".into()) } });
    match cloud_of(&answers(&pool, 1)[0]) {
        cloud::Event::Listed { ask: 3, account, result: Ok(listing) } => {
            assert_eq!(account, "a1");
            let mut names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
            names.sort_unstable();
            assert_eq!(names, ["notes.txt", "plan.pdf"]);
        }
        other => panic!("{other:?}"),
    }
}

/// Made, changed, then taken off, sent at once: answered in that order, the ordered thread's.
#[test]
fn a_link_made_then_changed_then_removed_answers_three_times_in_order() {
    let server = fake_nextcloud::serve(files());
    let account = account(&server);
    let (mut pool, _) = signed_in("cloud-link-order", &account);
    let link = first_link("/Documents/plan.pdf");
    let rights = LinkRights::default();
    let changed = LinkRights { note: "For the site visit".into(), ..LinkRights::default() };
    pool.submit(Job::Cloud {
        job: cloud::Job::Share {
            ask: 1,
            account: account.clone(),
            path: link.path.clone(),
            label: "Budget".into(),
            rights: rights.clone(),
            password: None,
        },
    });
    pool.submit(Job::Cloud {
        job: cloud::Job::Set { ask: 2, account: account.clone(), link: link.clone(), rights: changed.clone(), password: PasswordChange::Keep },
    });
    pool.submit(Job::Cloud { job: cloud::Job::Unshare { account: account.clone(), link: link.clone() } });
    let events = answers(&pool, 3);
    match events.iter().map(cloud_of).collect::<Vec<_>>()[..] {
        [
            cloud::Event::Shared { ask: 1, result: Ok(made), .. },
            cloud::Event::Set { ask: 2, result: Ok(set), .. },
            cloud::Event::Unshared { link: gone, result: Ok(()), .. },
        ] => {
            assert_eq!(made.at, link);
            assert_eq!(set.rights.note, changed.note);
            assert_eq!(gone, &link);
        }
        ref other => panic!("{other:?}"),
    }
    assert!(server.data.lock().unwrap().dav.public.iter().all(|s| s.gone));
}

/// A copy and an upload don't wait on the thread of the calls: it is never started for them.
#[test]
fn a_copy_and_an_upload_answer_from_their_own_threads() {
    let server = fake_nextcloud::serve(files());
    let account = account(&server);
    let (mut pool, _) = signed_in("cloud-transfers", &account);
    let dir = scratch("upload");
    let file = dir.join("x.bin");
    std::fs::write(&file, "big").unwrap();
    pool.submit(fetch(4, &account, "/Documents/plan.pdf"));
    pool.submit(Job::Cloud {
        job: cloud::Job::Upload { ask: 5, account: account.clone(), file: file.to_string_lossy().into_owned(), folder: "Sent attachments".into() },
    });
    let mut events = answers(&pool, 2);
    events.sort_by_key(|e| matches!(cloud_of(e), cloud::Event::Uploaded { .. }));
    match events.iter().map(cloud_of).collect::<Vec<_>>()[..] {
        [cloud::Event::Fetched { ask: 4, result: Ok((name, bytes)), .. }, cloud::Event::Uploaded { ask: 5, result: Ok(at), .. }] => {
            assert_eq!((name.as_str(), bytes.as_slice()), ("plan.pdf", b"plan".as_slice()));
            assert_eq!(at, "/Sent attachments/x.bin");
        }
        ref other => panic!("{other:?}"),
    }
    assert!(pool.nextcloud_jobs.calls.is_none(), "a transfer went to the thread of the calls");
    assert_eq!(server.data.lock().unwrap().dav.files.get("/Sent attachments/x.bin").map(String::as_str), Some("big"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server that takes its time to look through all the folders holds nothing else back: a folder
/// of the same account opened meanwhile is listed at once.
#[test]
fn a_slow_search_does_not_hold_a_folder_back() {
    // The fake answers one request at a time: the account's folders are asked of another.
    let slow = fake_nextcloud::serve(files());
    let hold = Arc::default();
    slow.data.lock().unwrap().dav.hold_queries = Some(Arc::clone(&hold));
    let quick = fake_nextcloud::serve(files());
    let (looked, listed) = (account(&slow), account(&quick));
    assert_eq!(looked.id, listed.id);
    let (mut pool, creds) = signed_in("cloud-slow-search", &looked);
    creds.set_secret(&listed, &secret_name(&listed), crate::fake_nextcloud::APP_PASSWORD).unwrap();
    let of = cloud::Place::Named("plan".into());
    pool.submit(Job::Cloud { job: cloud::Job::List { ask: 1, account: looked, of } });
    hold.come();
    pool.submit(Job::Cloud { job: cloud::Job::List { ask: 2, account: listed, of: cloud::Place::Folder("/Documents".into()) } });
    let first = answers(&pool, 1);
    assert!(matches!(first.first().map(cloud_of), Some(cloud::Event::Listed { ask: 2, result: Ok(_), .. })), "{first:?}");
    hold.let_go();
    match answers(&pool, 1).first().map(cloud_of) {
        Some(cloud::Event::Listed { ask: 1, account, result: Ok(found) }) => {
            assert_eq!(account, "a1");
            assert_eq!(found.entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["/Documents/plan.pdf"]);
        }
        other => panic!("{other:?}"),
    }
}

/// Four of an account's files going down at once: a fifth is refused at once, then goes once
/// they have ended.
#[test]
fn a_fifth_transfer_of_an_account_is_refused() {
    let mut data = files();
    data.dav.wait_ms = 150;
    let server = fake_nextcloud::serve(data);
    let account = account(&server);
    let (mut pool, _) = signed_in("cloud-fifth", &account);
    for ask in 1..=5 {
        pool.submit(fetch(ask, &account, "/Documents/plan.pdf"));
    }
    let events = answers(&pool, 5);
    match cloud_of(&events[0]) {
        cloud::Event::Fetched { ask: 5, result: Err(NextcloudError::Failed(why)), .. } => assert_eq!(why, TOO_MANY),
        other => panic!("{other:?}"),
    }
    for event in &events[1..] {
        assert!(matches!(cloud_of(event), cloud::Event::Fetched { ask: 1..=4, result: Ok(_), .. }), "{event:?}");
    }
    // The files asked for (the user's id read beside them, before the first is known).
    assert_eq!(server.routes().iter().filter(|r| r.contains("/remote.php/dav/")).count(), MAX_TRANSFERS);
    // Their places given back: the next goes.
    pool.submit(fetch(6, &account, "/Documents/notes.txt"));
    let events = answers(&pool, 1);
    assert!(matches!(cloud_of(&events[0]), cloud::Event::Fetched { ask: 6, result: Ok(_), .. }), "{events:?}");
}

#[test]
fn without_sign_in_every_cloud_job_says_sign_in() {
    let server = fake_nextcloud::serve(files());
    let account = account(&server);
    let (mut pool, _) = pool("cloud-no-sign-in");
    let link = first_link("/Documents/plan.pdf");
    let jobs = [
        cloud::Job::List { ask: 1, account: account.clone(), of: cloud::Place::Folder("/".into()) },
        cloud::Job::Share {
            ask: 2,
            account: account.clone(),
            path: link.path.clone(),
            label: String::new(),
            rights: LinkRights::default(),
            password: None,
        },
        cloud::Job::Check { ask: 3, account: account.clone(), link: link.clone() },
        cloud::Job::Set { ask: 4, account: account.clone(), link: link.clone(), rights: LinkRights::default(), password: PasswordChange::Remove },
        cloud::Job::Unshare { account: account.clone(), link },
        cloud::Job::Fetch { ask: 6, account: account.clone(), path: "/Documents/plan.pdf".into() },
        cloud::Job::Upload { ask: 7, account: account.clone(), file: "/nowhere/x.bin".into(), folder: "Sent attachments".into() },
    ];
    let count = jobs.len();
    for job in jobs {
        pool.submit(Job::Cloud { job });
    }
    let events = answers(&pool, count);
    assert_eq!(events.len(), count);
    for event in &events {
        assert_eq!(error_of(event), Some(&NextcloudError::SignIn), "{event:?}");
    }
    assert_eq!(server.routes(), Vec::<String>::new());
}

/// A link's password goes to the server, and comes back in no answer.
#[test]
fn no_cloud_answer_carries_a_password() {
    let server = fake_nextcloud::serve(files());
    let account = account(&server);
    let (mut pool, _) = signed_in("cloud-no-password", &account);
    let link = first_link("/Documents/plan.pdf");
    pool.submit(Job::Cloud {
        job: cloud::Job::Share {
            ask: 1,
            account: account.clone(),
            path: link.path.clone(),
            label: "Budget".into(),
            rights: LinkRights::default(),
            password: Some(Secret::from(LINK_PASSWORD)),
        },
    });
    pool.submit(Job::Cloud { job: cloud::Job::Check { ask: 2, account: account.clone(), link: link.clone() } });
    pool.submit(Job::Cloud {
        job: cloud::Job::Set {
            ask: 3,
            account: account.clone(),
            link: link.clone(),
            rights: LinkRights::default(),
            password: PasswordChange::Set(Secret::from(OTHER_PASSWORD)),
        },
    });
    let events = answers(&pool, 3);
    for event in &events {
        assert!(
            matches!(cloud_of(event), cloud::Event::Shared { result: Ok(l), .. } | cloud::Event::Checked { result: Ok(l), .. } | cloud::Event::Set { result: Ok(l), .. } if l.protected),
            "{event:?}"
        );
    }
    shows_no_secret(&events);
    let seen = format!("{events:?}");
    for password in [LINK_PASSWORD, OTHER_PASSWORD] {
        assert!(!seen.contains(password), "a link's password in an answer");
    }
    assert!(server.data.lock().unwrap().link_password_is(link.id, OTHER_PASSWORD));
}

/// With no thread to run it, a transfer is answered at once, and gives its place back.
#[test]
fn a_transfer_without_a_thread_is_refused() {
    let server = fake_nextcloud::serve(files());
    let account = account(&server);
    let (mut pool, _) = signed_in("cloud-no-thread", &account);
    pool.no_threads = true;
    pool.submit(fetch(1, &account, "/Documents/plan.pdf"));
    let events = answers(&pool, 1);
    assert!(matches!(cloud_of(&events[0]), cloud::Event::Fetched { ask: 1, result: Err(NextcloudError::Failed(_)), .. }), "{events:?}");
    assert_eq!(pool.nextcloud_jobs.transfers.get("a1").map(|n| n.load(Ordering::Acquire)), Some(0));
    assert_eq!(server.routes(), Vec::<String>::new());
}

/// A transfer whose work panics is answered in failure, and gives its place back.
#[test]
fn a_transfer_that_panics_is_answered() {
    let server = fake_nextcloud::serve(files());
    let account = account(&server);
    let (mut pool, _) = signed_in("cloud-panic", &account);
    pool.nextcloud_jobs.client = Arc::new(|_: &AccountConfig, _: Arc<dyn Credentials>| -> Option<Nextcloud> { panic!("a client nobody thought of") });
    pool.submit(fetch(1, &account, "/Documents/plan.pdf"));
    let events = answers(&pool, 1);
    assert!(matches!(cloud_of(&events[0]), cloud::Event::Fetched { ask: 1, result: Err(NextcloudError::Failed(_)), .. }), "{events:?}");
    assert_eq!(pool.nextcloud_jobs.transfers.get("a1").map(|n| n.load(Ordering::Acquire)), Some(0));
}

/// Signed in with an app password whose login isn't the user's id there (an address, a
/// directory's own id): the files are found under the id the server says, read once.
#[test]
fn an_app_password_whose_login_isnt_the_id_lists_the_users_files() {
    let server = fake_nextcloud::serve(Data { user_id: Some("9f2c-uuid".into()), ..files() });
    let account = account(&server);
    let (mut pool, _) = signed_in("cloud-user-id", &account);
    for ask in [1, 2] {
        pool.submit(Job::Cloud { job: cloud::Job::List { ask, account: account.clone(), of: cloud::Place::Folder("/Documents".into()) } });
        match cloud_of(&answers(&pool, 1)[0]) {
            cloud::Event::Listed { result: Ok(listing), .. } => assert_eq!(listing.entries.len(), 2),
            other => panic!("{other:?}"),
        }
    }
    let asked = server.calls().iter().filter(|c| c.target.contains("cloud/user")).count();
    assert_eq!(asked, 1, "the id is read once: {:?}", server.routes());
}
