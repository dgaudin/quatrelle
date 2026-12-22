// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A session: the token renewed once when stale or refused, going on from a kept sign-in (and
//! never another account's), no network, switching off, signing out, a panic in a step, and what
//! the log says.

use super::*;

#[test]
fn a_401_renews_once_and_retries() {
    // The token refused once: renewed, and the request made again.
    let mut teams = one_chat();
    teams.refuse_once = Some("chats");
    let r = rig(teams, grant(Some(TENANT)));
    r.sign_in("organizations");
    let seen = r.wait("the list read", |e| said(e, &Status::UpToDate) || said(e, &Status::SignInAgain));
    assert!(!said(&seen, &Status::SignInAgain), "{seen:?}");
    assert_eq!(r.desk.renewed.load(Ordering::SeqCst), 1, "one renewal");
    assert_eq!(*r.desk.presented.lock().unwrap(), [REFRESH]);
    assert_eq!(r.hits("chats"), 2, "refused, then read");

    // The renewed token refused too: sign in again, and nothing more is asked of Teams.
    let mut teams = one_chat();
    teams.token_expires = Some(("chats", 1, "a-token-nobody-has".into()));
    let r = rig(teams, grant(Some(TENANT)));
    r.sign_in("organizations");
    let seen = r.wait("sign in again", |e| said(e, &Status::UpToDate) || said(e, &Status::SignInAgain));
    assert!(said(&seen, &Status::SignInAgain) && !said(&seen, &Status::UpToDate), "{seen:?}");
    assert_eq!((r.desk.renewed.load(Ordering::SeqCst), r.hits("chats")), (1, 2), "one renewal, one retry");
    let before = r.all_hits();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(r.all_hits(), before, "polling stopped");
    assert_eq!(r.desk.renewed.load(Ordering::SeqCst), 1);

    // A renewal refused: the same, without a retry.
    let mut teams = one_chat();
    teams.refuse_once = Some("chats");
    let r = rig(teams, grant(Some(TENANT)));
    r.desk.refuse.store(true, Ordering::SeqCst);
    r.sign_in("organizations");
    let seen = r.wait("sign in again", |e| said(e, &Status::UpToDate) || said(e, &Status::SignInAgain));
    assert!(said(&seen, &Status::SignInAgain), "{seen:?}");
    assert_eq!((r.desk.renewed.load(Ordering::SeqCst), r.hits("chats")), (1, 1));
}

#[test]
fn a_stale_token_is_renewed_once_after_a_sleep() {
    let server = serve_teams(one_chat());
    let (mut w, desk, seen, _) = by_hand(&server, grant(Some(TENANT)));
    let t0 = Instant::now();
    w.job(Job::SignIn { client_id: CLIENT.into(), tenant: "organizations".into(), meetings: false, leave: false });
    // The first pass over: the list, then its chat's members and messages.
    turn_until(&mut w, t0, "the first pass", |_| teams_of(&seen).iter().any(|e| matches!(e, model::Event::Chats { .. })));
    assert!(listed(&teams_of(&seen)));
    assert_eq!((desk.renewed.load(Ordering::SeqCst), hits(&server, "chats")), (0, 1));

    // The computer slept the night: the wall clock went on, so the token has run out, and every
    // cadence is due at once.
    w.tokens.as_mut().unwrap().expires_at = now_unix() - 8 * 3600;
    let woke = t0 + Duration::from_secs(8 * 3600);
    w.turn(woke);
    assert_eq!(desk.renewed.load(Ordering::SeqCst), 1, "renewed at the first tick, before anything is asked");
    for i in 1..6 {
        w.turn(woke + Duration::from_millis(200 * i));
    }
    assert_eq!(desk.renewed.load(Ordering::SeqCst), 1, "and once");
    assert_eq!(hits(&server, "chats"), 2, "one list for the night, not the ones missed");
    assert!(!said(&teams_of(&seen), &Status::SignInAgain));

    // A token within its last minute is renewed too, before it runs out mid-request.
    w.tokens.as_mut().unwrap().expires_at = now_unix() + 30;
    w.turn(woke + Duration::from_secs(60));
    assert_eq!(desk.renewed.load(Ordering::SeqCst), 2);

    // A sign-in service whose tokens have run out as they come isn't asked at every turn.
    desk.short.store(true, Ordering::SeqCst);
    w.tokens.as_mut().unwrap().expires_at = now_unix() - 1;
    let later = woke + Duration::from_secs(120);
    for i in 0..100 {
        w.turn(later + Duration::from_millis(100 * i));
    }
    assert_eq!(desk.renewed.load(Ordering::SeqCst), 3, "one renewal in ten seconds of turns");
    w.turn(later + Duration::from_secs(31));
    assert_eq!(desk.renewed.load(Ordering::SeqCst), 4, "and the next half a minute on");
    assert!(!said(&teams_of(&seen), &Status::SignInAgain));
}

#[test]
fn switching_off_stops_within_a_second() {
    // 300 chats: six pages of the list, a second apart.
    let chats = (0..300).map(|i| chat(&format!("19:c{i}@thread.v2"), T0 + i * MINUTE, 1)).collect();
    let r = rig(teams_with(chats), grant(Some(TENANT)));
    r.sign_in("organizations");
    let seen = r.wait("the second page of the list", |e| failed(e) || r.hits("chats") >= 2);
    assert!(account(&seen).is_some() && !failed(&seen), "{seen:?}");
    // The third page waits for its second (one list read a second), 700 ms from now: the switch
    // comes during that wait, which a sleep wouldn't hear.
    std::thread::sleep(Duration::from_millis(300));
    let (pages, all) = (r.hits("chats"), r.all_hits());
    r.handle.submit(Job::Stop);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(r.all_hits(), all, "no request after the switch: it was heard before the third page");
    assert!(pages < 6, "switched off in the middle of the list: {pages} pages");
    // The worker stays for what comes next, and ends with its channel (the pool's), at once.
    r.handle.submit(Job::Start { settings: settings(ME) });
    r.wait("the list again, once switched on", |e| listed(e) || said(e, &Status::SignInAgain) || failed(e));
    assert!(r.all_hits() > all, "switched on again, the same worker goes on");
    let Rig { handle, .. } = r;
    assert!(handle.ends_within(Duration::from_secs(1)), "still running a second after its channel closed");
}

#[test]
fn switching_off_stops_within_a_second_during_history() {
    // Eight pages of history, read a second apart (one read of a chat a second): the switch comes
    // during the wait for the next one.
    let r = rig(teams_with(vec![chat(CHAT, T0, 400)]), grant(Some(TENANT)));
    r.sign_in("organizations");
    let history = || {
        let data = r.server.data.lock().unwrap();
        data.teams.as_ref().unwrap().message_reads.iter().filter(|(_, f)| f.starts_with("lastModifiedDateTime lt ")).count()
    };
    let seen = r.wait("the second page of history", |e| failed(e) || history() >= 2);
    assert!(!failed(&seen), "{seen:?}");
    std::thread::sleep(Duration::from_millis(300));
    let (pages, all) = (history(), r.all_hits());
    r.handle.submit(Job::Stop);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(r.all_hits(), all, "no request after the switch: it was heard before the next page");
    assert!(pages < 8, "switched off in the middle of the history: {pages} pages");
}

/// A keychain that notes, each time the refresh token is deleted, whether the copy's file was
/// still there.
struct Watched {
    inner: MemoryCredentials,
    file: PathBuf,
    there: Mutex<Vec<bool>>,
}

impl Credentials for Watched {
    fn get(&self, a: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        self.inner.get(a)
    }
    fn set(&self, a: &AccountConfig, p: &str) -> std::result::Result<(), String> {
        self.inner.set(a, p)
    }
    fn delete(&self, a: &AccountConfig) {
        self.inner.delete(a)
    }
    fn get_smtp(&self, a: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        self.inner.get_smtp(a)
    }
    fn set_smtp(&self, a: &AccountConfig, p: &str) -> std::result::Result<(), String> {
        self.inner.set_smtp(a, p)
    }
    fn delete_smtp(&self, a: &AccountConfig) {
        self.inner.delete_smtp(a)
    }
    fn get_secret(&self, a: &AccountConfig, what: &str) -> Option<quatrelle_model::job::Zeroizing<String>> {
        self.inner.get_secret(a, what)
    }
    fn set_secret(&self, a: &AccountConfig, what: &str, secret: &str) -> std::result::Result<(), String> {
        self.inner.set_secret(a, what, secret)
    }
    fn delete_secret(&self, a: &AccountConfig, what: &str) {
        self.there.lock().unwrap().push(self.file.exists());
        self.inner.delete_secret(a, what)
    }
}

#[test]
fn sign_out_deletes_the_token_then_the_copy_if_asked() {
    let t = temp("sign-out");
    let files = t.join("files");
    let file = files.join("Teams.quatrelle");
    let creds = Arc::new(Watched { inner: MemoryCredentials::default(), file: file.clone(), there: Mutex::new(Vec::new()) });
    let store = Store::open_packed(t.join("app"), &files).unwrap();
    let r = rig_with(one_chat(), grant(Some(TENANT)), store.clone(), creds.clone(), Hooks::default());
    r.sign_in("organizations");
    r.wait("the first list", |e| said(e, &Status::UpToDate));
    assert!(file.exists() && r.kept().is_some());

    // Signed out, the copy kept: the token goes, the file stays, and Teams is asked nothing more.
    r.handle.submit(Job::SignOut { delete_copy: false });
    r.wait("signed out", |e| said(e, &Status::SignedOut));
    assert_eq!(r.kept(), None);
    assert!(file.exists(), "the copy is kept");
    let before = r.all_hits();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(r.all_hits(), before, "nothing more is asked once signed out");

    // The copy deleted, by a worker that never opened it (the pool lets a worker go once signed
    // out): the file goes, and every copy of it set aside as damaged, whichever name it had;
    // another account's files stay, and so does a copy set aside for the user to keep.
    let gone = [files.join("Teams.quatrelle.damaged"), files.join("Teams (2).quatrelle.damaged")];
    let stay = [files.join("Notes.quatrelle.damaged"), files.join("Teams-1a2b3c4d.quatrelle.old"), files.join("Teams (x).quatrelle.damaged")];
    for f in gone.iter().chain(&stay) {
        std::fs::write(f, b"x").unwrap();
    }
    creds.set_secret(&keyring(), REFRESH_KEY, REFRESH).unwrap();
    let seen = Seen::default();
    let again =
        start_with(store, creds.clone(), emit_into(&seen), r.server.base.clone(), Box::new(AtDesk(r.desk.clone())), Hooks::default()).unwrap();
    again.submit(Job::SignOut { delete_copy: true });
    let until = Instant::now() + WAIT;
    while !said(&teams_of(&seen), &Status::SignedOut) {
        assert!(Instant::now() < until, "never signed out: {:?}", teams_of(&seen));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(creds.get_secret(&keyring(), REFRESH_KEY), None);
    assert!(!file.exists(), "the copy is deleted");
    assert!(gone.iter().all(|f| !f.exists()), "and every copy of it set aside as damaged");
    assert!(stay.iter().all(|f| f.exists()), "what isn't the copy's stays");
    assert_eq!(*creds.there.lock().unwrap(), [true, true], "the token is deleted first, each time: the file was still there");
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn start_goes_on_from_the_kept_sign_in_and_never_opens_the_browser() {
    // No sign-in kept: it says to sign in again, and waits for the user to.
    let r = rig(one_chat(), grant(Some(TENANT)));
    r.handle.submit(Job::Start { settings: settings(ME) });
    r.wait("sign in again", |e| said(e, &Status::SignInAgain));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(r.desk.authorized.load(Ordering::SeqCst), 0);
    assert!(!r.opened_the_browser());
    assert_eq!(r.all_hits(), 0);
    assert!(r.store.snapshot(|_| true).iter().any(|(path, _)| path.ends_with("identity.json")), "the copy is open to read all the same");

    // One kept: renewed, Graph asked who it is, and the list read.
    let r = rig(one_chat(), grant(Some(TENANT)));
    r.creds.set_secret(&keyring(), REFRESH_KEY, REFRESH).unwrap();
    r.handle.submit(Job::Start { settings: settings(ME) });
    let seen = r.wait("the first list", |e| said(e, &Status::UpToDate) || said(e, &Status::SignInAgain));
    assert!(!said(&seen, &Status::SignInAgain), "{seen:?}");
    assert_eq!((r.desk.authorized.load(Ordering::SeqCst), r.desk.renewed.load(Ordering::SeqCst)), (0, 1));
    assert_eq!(*r.desk.presented.lock().unwrap(), [REFRESH]);
    assert!(!r.opened_the_browser());
    assert_eq!((r.hits("me"), r.hits("chats")), (1, 1));
    assert!(r.store.snapshot(|_| true).iter().any(|(path, _)| path.ends_with("identity.json")), "the copy is opened");

    // Switched off in the Options, or nobody signed in there: nothing runs, whatever is kept.
    for off in [TeamsSettings { on: false, ..settings(ME) }, TeamsSettings { signed_in: false, ..settings(ME) }] {
        let r = rig(one_chat(), grant(Some(TENANT)));
        r.creds.set_secret(&keyring(), REFRESH_KEY, REFRESH).unwrap();
        r.handle.submit(Job::Start { settings: off });
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!((r.desk.renewed.load(Ordering::SeqCst), r.all_hits()), (0, 0));
        assert!(teams_of(&r.seen).is_empty() && r.store.snapshot(|_| true).is_empty());
    }

    // Options (read back from a file) that name a directory by its id and another organisation
    // for the account: not gone on with.
    let r = rig(one_chat(), grant(Some(TENANT)));
    r.creds.set_secret(&keyring(), REFRESH_KEY, REFRESH).unwrap();
    r.handle.submit(Job::Start { settings: TeamsSettings { tenant: "aaaaaaaa-1111-2222-3333-bbbbbbbbbbbb".into(), ..settings(ME) } });
    r.wait("sign in again", |e| said(e, &Status::SignInAgain));
    assert_eq!((r.desk.renewed.load(Ordering::SeqCst), r.all_hits()), (0, 0));
    assert!(r.store.snapshot(|_| true).is_empty(), "and no copy is opened for it");
}

#[test]
fn start_again_for_the_account_going_only_takes_the_options() {
    let server = serve_teams(one_chat());
    let (mut w, desk, seen, creds) = by_hand(&server, grant(Some(TENANT)));
    creds.set_secret(&keyring(), REFRESH_KEY, REFRESH).unwrap();
    let t0 = Instant::now();
    w.job(Job::Start { settings: settings(ME) });
    w.turn(t0);
    assert!(listed(&teams_of(&seen)), "{:?}", teams_of(&seen));
    let before = (desk.renewed.load(Ordering::SeqCst), hits(&server, "me"), teams_of(&seen).len());
    w.job(Job::Start { settings: TeamsSettings { notify: false, object_id: ME.to_uppercase(), ..settings(ME) } });
    w.turn(t0 + Duration::from_millis(100));
    assert_eq!((desk.renewed.load(Ordering::SeqCst), hits(&server, "me"), teams_of(&seen).len()), before, "nothing is begun again");
    assert!(!w.settings.notify && w.client.is_some());
}

#[test]
fn a_kept_sign_in_of_another_account_is_never_used_for_this_copy() {
    // The Options say one account; the token kept is another's (Graph says whose it is).
    let r = rig(one_chat(), grant(Some(TENANT)));
    r.creds.set_secret(&keyring(), REFRESH_KEY, REFRESH).unwrap();
    r.handle.submit(Job::Start { settings: settings("u-someone-else") });
    let seen = r.wait("sign in again", |e| said(e, &Status::UpToDate) || said(e, &Status::SignInAgain));
    assert!(said(&seen, &Status::SignInAgain) && !said(&seen, &Status::UpToDate), "{seen:?}");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((r.hits("me"), r.hits("chats"), r.hits("members")), (1, 0, 0), "who it is, and nothing of its chats");
}

#[test]
fn offline_at_start_is_said_and_tried_again_without_haste() {
    let server = serve_teams(one_chat());
    let (mut w, desk, seen, creds) = by_hand(&server, grant(Some(TENANT)));
    creds.set_secret(&keyring(), REFRESH_KEY, REFRESH).unwrap();
    desk.offline.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    w.job(Job::Start { settings: settings(ME) });
    w.turn(t0);
    let said_so = teams_of(&seen);
    assert!(said(&said_so, &Status::Offline) && !said(&said_so, &Status::SignInAgain), "{said_so:?}");
    assert!(w.copy.is_some(), "the copy is open to read all the same");
    // Back, but not tried at every turn.
    desk.offline.store(false, Ordering::SeqCst);
    for ms in [100, 500, 2000] {
        w.turn(t0 + Duration::from_millis(ms));
    }
    assert_eq!(desk.renewed.load(Ordering::SeqCst), 0, "not tried again at once");
    for secs in [11, 12, 13] {
        w.turn(t0 + Duration::from_secs(secs));
    }
    assert_eq!(desk.renewed.load(Ordering::SeqCst), 1);
    assert!(listed(&teams_of(&seen)), "{:?}", teams_of(&seen));
    assert_eq!(creds.get_secret(&keyring(), REFRESH_KEY).as_deref().map(String::as_str), Some(REFRESH), "the sign-in is still kept");
}

#[test]
fn a_panic_in_a_step_waits_and_goes_on() {
    let hooks = Hooks { trip_list: Arc::new(AtomicU32::new(1)), panic_wait: Some(Duration::from_secs(3)), ..Hooks::default() };
    let r = rig_with(one_chat(), grant(Some(TENANT)), Store::memory(), Arc::new(Kept::default()), hooks);
    r.sign_in("organizations");
    // (The last the sign-in says: a busy machine said it after the account.)
    let settled = |e: &[model::Event]| e.iter().any(|x| matches!(x, model::Event::LocalSettings { .. }));
    let signed_in = r.wait("the account and its settings", |e| (account(e).is_some() && settled(e)) || failed(e));
    let at = Instant::now();
    // The first list pass panics: nothing is said or asked for the wait.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(r.hits("chats"), 0, "the step that panicked asked nothing");
    assert_eq!(teams_of(&r.seen), signed_in, "and nothing is said while it waits");
    // Then it lists, as if nothing had happened.
    r.wait("the list after the wait", |e| said(e, &Status::UpToDate));
    assert!(at.elapsed() >= Duration::from_secs(2), "{:?}", at.elapsed());
    assert_eq!(r.hits("chats"), 1);
}

#[test]
fn logs_carry_no_id() {
    // Names, addresses, ids and a topic no other test has.
    const OID: &str = "u-zebra-oid-7731";
    const ORG: &str = "tenant-okapi-5519";
    const OPTIONS_TENANT: &str = "wombat.onmicrosoft.example";
    let zebra = FakeUser::new(OID, "Zebra Quagga");
    let numbat = FakeUser::new("u-numbat-oid-2204", "Numbat Lima");
    // 13 chats, so the lines of this test can be told from another's.
    let chats: Vec<FakeChat> = (0..13)
        .map(|i| {
            let mut c = FakeChat::new(&format!("19:okapi{i}@thread.v2"), "group", Some("Wombat budget"), vec![numbat.clone(), zebra.clone()]);
            c.tenant = Some("tenant-of-its-maker-9".into());
            let at = T0 + i * MINUTE;
            c.messages.push(FakeMessage::new(&at.to_string(), Some(&numbat.id), &rfc3339(at), "<p>Armadillo figures</p>"));
            c
        })
        .collect();
    let mut teams = FakeTeams { chats, ..FakeTeams::new(zebra, ORG) };
    teams.drive = Some("https://wombat-my.sharepoint.com/personal/zebra".into());
    teams.clock = Some(T0 + 40 * 24 * 60 * MINUTE);
    // One chat's messages refused from the first read, another's members.
    teams.forbid_reads.push("19:okapi3@thread.v2".into());
    teams.forbid_members.push("19:okapi5@thread.v2".into());
    let server = serve_teams(teams);
    let fake = |change: &dyn Fn(&mut FakeTeams)| change(server.data.lock().unwrap().teams.as_mut().unwrap());

    // The worker's lines and the copy's: tests run side by side, and others' lines aren't theirs
    // to answer for.
    let tap = crate::fakes::logs::tap(|l| l.starts_with("teams: ") || l.starts_with("Teams copy: "));
    // Such a line of another test's.
    log::info!("a1: riley@contoso.example moved to 19:elsewhere@thread.v2");
    // No `tid`: the organisation is found by reading chats and their members.
    let (mut w, _, seen, _) = by_hand(&server, grant(None));
    let t0 = Instant::now();
    w.job(Job::SignIn { client_id: CLIENT.into(), tenant: OPTIONS_TENANT.into(), meetings: false, leave: false });
    turn_until(&mut w, t0, "the account", |_| account(&teams_of(&seen)).is_some() || failed(&teams_of(&seen)));
    assert_eq!(tenant_of(&teams_of(&seen)), Some(ORG), "{:?}", teams_of(&seen));
    let mut at = Duration::ZERO;
    let mut turns = |w: &mut Worker, span: Duration| {
        let end = at + span;
        while at < end {
            at += Duration::from_millis(100);
            w.turn(t0 + at);
        }
    };
    // A sync pass: the list, each chat's members and messages, the refusals among them.
    turns(&mut w, Duration::from_secs(5));
    let rows = teams_of(&seen).iter().filter_map(|e| if let model::Event::Chats { rows } = e { Some(rows.len()) } else { None }).sum::<usize>();
    assert_eq!(rows, 13, "{:?}", teams_of(&seen));
    // A new message, read in the next pass; then the list fails once, is refused for its token
    // the next time, and is read; a chat is opened.
    fake(&|t| {
        let at = T0 + 40 * 24 * 60 * MINUTE + MINUTE;
        t.clock = Some(at + 1000);
        let c = t.chat_mut("19:okapi7@thread.v2").unwrap();
        c.messages.push(FakeMessage::new(&at.to_string(), Some("u-numbat-oid-2204"), &rfc3339(at), "<p>Aardvark totals</p>"));
    });
    turns(&mut w, Duration::from_secs(11));
    fake(&|t| {
        t.fail_next.insert("chats".into(), 1);
    });
    turns(&mut w, Duration::from_secs(11));
    fake(&|t| t.refuse_once = Some("chats"));
    turns(&mut w, Duration::from_secs(11));
    w.job(Job::Open { chat: Some("19:okapi7@thread.v2".into()) });
    turns(&mut w, Duration::from_secs(4));
    assert!(said(&teams_of(&seen), &Status::UpToDate), "{:?}", teams_of(&seen));
    assert!(teams_of(&seen).iter().any(|e| matches!(e, model::Event::Messages { fresh: true, .. })), "{:?}", teams_of(&seen));
    w.job(Job::SignOut { delete_copy: true });
    assert!(said(&teams_of(&seen), &Status::SignedOut));

    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.starts_with("teams: ") && l.contains("13 conversations")), "the worker's lines are heard: {lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("teams: ") && l.contains("HTTP 500")), "a failure is said by its status: {lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("teams: ") && l.contains("HTTP 403")), "and a refusal: {lines:?}");
    let private = [
        OID,
        ORG,
        OPTIONS_TENANT,
        CLIENT,
        "numbat",
        "zebra",
        "quagga",
        "exemple",
        "okapi",
        "wombat",
        "armadillo",
        "aardvark",
        "tenant-of-its-maker",
        "contoso",
        "@thread.v2",
        "sharepoint",
        REFRESH,
        TOKEN,
        SIGN_IN_PAGE,
    ];
    for line in &lines {
        let lower = line.to_lowercase();
        for p in private {
            assert!(!lower.contains(&p.to_lowercase()), "{p:?} in the log: {line}");
        }
    }
}

#[test]
fn log_hashes_are_keyed_and_short() {
    let server = serve_teams(one_chat());
    let (a, ..) = by_hand(&server, grant(None));
    let (b, ..) = by_hand(&server, grant(None));
    let hash = a.hashed(CHAT);
    assert!(hash.len() == 8 && hash.bytes().all(|c| c.is_ascii_hexdigit()), "{hash}");
    assert_eq!(a.hashed(CHAT), hash, "the same while the worker lives");
    assert_ne!(a.hashed("19:other@thread.v2"), hash);
    assert_ne!(b.hashed(CHAT), hash, "another key at every start: a hash says nothing from one run to the next");
    // Not the plain SHA-256 of the id, which anyone could work out.
    use sha2::Digest;
    let plain: String = sha2::Sha256::digest(CHAT.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect();
    assert_ne!(hash, plain);
}

#[test]
fn a_message_without_an_id_is_never_kept() {
    let msg = |id: &str, unshowable: bool| ChatMessage { id: id.into(), chat: CHAT.into(), unshowable, ..ChatMessage::default() };
    let kept = with_ids(vec![msg("1", false), msg("", true), msg("2", true), msg("", false)]);
    assert_eq!(
        kept.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["1", "2"],
        "one that can't be shown is kept by its id; none under an empty one"
    );
}

/// One worker for the pool's life (the copy has one writer, the token one keeper): switched off
/// or signed out it stays, asking nothing, and takes the jobs after in their order. A worker let
/// go while a request of its was stalled would run its sign-out late, over the sign-in made since.
#[test]
fn a_sign_out_stalled_behind_a_request_never_undoes_the_sign_in_after_it() {
    use quatrelle_model::Job as Any;
    let mut teams = one_chat();
    teams.hold = Some(("chats", Duration::from_secs(2)));
    let server = serve_teams(teams);
    let (desk, creds, store) = (desk(grant(Some(TENANT))), Arc::new(Kept::default()), Store::memory());
    let mut pool = crate::worker::Pool::new(store.clone(), creds.clone());
    pool.teams_test.at = Some((server.base.clone(), Box::new(move || Box::new(AtDesk(desk.clone())))));
    let sign_in = || Any::Teams { job: Job::SignIn { client_id: CLIENT.into(), tenant: "organizations".into(), meetings: false, leave: false } };
    let mut seen: Vec<model::Event> = Vec::new();
    let hear = |pool: &crate::worker::Pool, seen: &mut Vec<model::Event>| {
        seen.extend(pool.wait(Duration::from_millis(20)).into_iter().filter_map(|e| if let Event::Teams { event } = e { Some(event) } else { None }));
    };
    pool.submit(sign_in());
    // The first read of the list is with Graph, which holds its answer.
    let until = Instant::now() + WAIT;
    while hits(&server, "chats") == 0 {
        assert!(Instant::now() < until, "the list was never asked for: {seen:?}");
        hear(&pool, &mut seen);
    }
    let held = Instant::now();
    pool.submit(Any::Teams { job: Job::SignOut { delete_copy: true } });
    pool.submit(sign_in());
    // Past the held answer, and whatever a worker stalled behind it would do then.
    let accounts = |seen: &[model::Event]| seen.iter().filter(|e| matches!(e, model::Event::Account { .. })).count();
    while held.elapsed() < Duration::from_secs(4) || (accounts(&seen) < 2 && Instant::now() < until) {
        hear(&pool, &mut seen);
    }
    assert_eq!(accounts(&seen), 2, "{seen:?}");
    let out = seen.iter().position(|e| *e == status(Status::SignedOut)).unwrap_or_else(|| panic!("never signed out: {seen:?}"));
    let again = seen.iter().rposition(|e| matches!(e, model::Event::Account { .. })).unwrap();
    assert!(out < again, "signed out, then signed in: {seen:?}");
    assert_eq!(
        creds.get_secret(&keyring(), REFRESH_KEY).as_deref().map(String::as_str),
        Some(REFRESH),
        "the sign-in made after the sign-out is kept"
    );
    assert!(store.snapshot(|_| true).iter().any(|(path, _)| path.ends_with("identity.json")), "and so is its copy");
    assert_eq!(pool.teams_test.started, 1, "one worker");
}

/// Review 1.5, network 1: the first read of the list answered a byte every 50 ms without end. The
/// request is given up at its deadline as the network's ("Offline"), and a sign-out asked while it
/// trickles is heard then: the keychain emptied within the deadline, not once the answer is over.
#[test]
fn a_sign_out_during_an_answer_that_trickles_is_heard_by_its_deadline() {
    let mut teams = one_chat();
    teams.trickle = Some(("chats", Duration::from_millis(50)));
    let hooks = Hooks { graph_deadline: Some(Duration::from_secs(1)), ..Hooks::default() };
    let r = rig_with(teams, grant(Some(TENANT)), Store::memory(), Arc::new(Kept::default()), hooks);
    r.sign_in("organizations");
    let until = Instant::now() + WAIT;
    while r.hits("chats") == 0 {
        assert!(Instant::now() < until, "the list was never asked for: {:?}", teams_of(&r.seen));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.kept().as_deref().map(String::as_str), Some(REFRESH));
    let asked = Instant::now();
    r.handle.submit(Job::SignOut { delete_copy: false });
    let seen = r.wait("the sign-out", |e| said(e, &Status::SignedOut));
    assert!(asked.elapsed() < Duration::from_secs(2), "heard {:?} after it was asked", asked.elapsed());
    assert_eq!(r.kept(), None, "the keychain emptied");
    let at = |s: &Status| seen.iter().position(|e| *e == status(s.clone()));
    assert!(at(&Status::Offline) < at(&Status::SignedOut) && at(&Status::Offline).is_some(), "the trickle was a cut, then the sign-out: {seen:?}");
}

#[test]
fn a_worker_with_nothing_to_ask_waits_on_its_channel() {
    let turns = Arc::new(AtomicU32::new(0));
    let r = rig_with(one_chat(), grant(Some(TENANT)), Store::memory(), Arc::new(Kept::default()), Hooks { turns: turns.clone(), ..Hooks::default() });
    // Nobody signed in.
    std::thread::sleep(Duration::from_millis(2300));
    assert_eq!(turns.load(Ordering::SeqCst), 0, "it woke with nothing to do");
    // Signed in, then switched off.
    r.sign_in("organizations");
    r.wait("the first list", |e| said(e, &Status::UpToDate) || failed(e));
    r.handle.submit(Job::Stop);
    std::thread::sleep(Duration::from_millis(300));
    let off = turns.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2300));
    assert_eq!(turns.load(Ordering::SeqCst), off, "switched off, it woke with nothing to do");
}

#[test]
fn the_loop_has_a_deadline_only_while_there_is_something_to_look_at() {
    let server = serve_teams(one_chat());
    let (mut w, _, seen, creds) = by_hand(&server, grant(Some(TENANT)));
    let t0 = Instant::now();
    assert!(w.wake(t0).is_none(), "nobody signed in");
    // A sign-in on its way: its answer is looked for.
    w.job(Job::SignIn { client_id: CLIENT.into(), tenant: "organizations".into(), meetings: false, leave: false });
    assert!(w.wake(t0).is_some_and(|at| at <= t0 + Duration::from_millis(200)));
    turn_until(&mut w, t0, "the first list", |_| listed(&teams_of(&seen)));
    assert!(w.wake(t0).is_some_and(|at| at > t0 && at <= t0 + Duration::from_secs(1)), "going: the next cadence");
    // Switched off, then on again with the sign-in kept, then signed out.
    w.job(Job::Stop);
    assert!(w.wake(t0).is_none() && w.client.is_none() && w.copy.is_none() && w.tokens.is_none(), "switched off");
    w.job(Job::Start { settings: settings(ME) });
    assert!(w.wake(t0).is_some());
    w.job(Job::SignOut { delete_copy: false });
    assert!(w.wake(t0).is_none() && w.copy.is_none(), "signed out");
    // Waiting to be signed in again.
    w.job(Job::Start { settings: settings(ME) });
    assert!(said(&teams_of(&seen), &Status::SignInAgain) && creds.get_secret(&keyring(), REFRESH_KEY).is_none());
    // The copy is there to read: its search index is read back first (a slice a turn, nothing
    // asked of Teams).
    assert!(w.wake(t0).is_some_and(|at| at <= t0 + Duration::from_millis(20)), "the index read back");
    for _ in 0..4 {
        w.turn(t0);
    }
    assert!(w.wake(t0).is_none(), "sign in again: nothing to look at until the user does");
}

/// "No keychain" says the session is going (without a lasting sign-in): it never stands in for
/// "Offline" or "sign in again" when those come, and comes back with the connection.
#[test]
fn no_keychain_never_hides_offline_or_sign_in_again() {
    let server = serve_teams(one_chat());
    let (desk, seen) = (desk(grant(Some(TENANT))), Seen::default());
    let mut w =
        Worker::new(Store::memory(), Arc::new(MemoryCredentials::default()), emit_into(&seen), server.base.clone(), Box::new(AtDesk(desk.clone())))
            .unwrap();
    let t0 = Instant::now();
    w.job(Job::SignIn { client_id: CLIENT.into(), tenant: "organizations".into(), meetings: false, leave: false });
    turn_until(&mut w, t0, "the first list", |_| account(&teams_of(&seen)).is_some());
    assert!(said(&teams_of(&seen), &Status::NoKeychain), "{:?}", teams_of(&seen));
    // The network gone at a renewal: said.
    desk.offline.store(true, Ordering::SeqCst);
    w.tokens.as_mut().unwrap().expires_at = now_unix() - 1;
    w.turn(t0 + Duration::from_secs(40));
    assert_eq!(teams_of(&seen).last(), Some(&status(Status::Offline)));
    // Back: going again (said at the next list), as for anyone (it was said it won't be
    // remembered; the engine keeps that).
    desk.offline.store(false, Ordering::SeqCst);
    for s in 51..75 {
        w.turn(t0 + Duration::from_secs(s));
    }
    let last = teams_of(&seen).into_iter().rev().find(|e| matches!(e, model::Event::Status { .. }));
    assert!(last.as_ref().is_some_and(|e| listed(std::slice::from_ref(e))), "{last:?}");
    // The sign-in refused: said, whatever the keychain.
    desk.refuse.store(true, Ordering::SeqCst);
    w.tokens.as_mut().unwrap().expires_at = now_unix() - 1;
    w.turn(t0 + Duration::from_secs(100));
    assert_eq!(teams_of(&seen).iter().rev().find(|e| matches!(e, model::Event::Status { .. })), Some(&status(Status::SignInAgain)));
}

/// Final review I5: "Work offline" reaches the Teams worker through the pool.
#[test]
fn work_offline_reaches_the_teams_worker() {
    use quatrelle_model::Job as Any;
    let server = serve_teams(one_chat());
    let (desk, creds, store) = (desk(grant(Some(TENANT))), Arc::new(Kept::default()), Store::memory());
    let mut pool = crate::worker::Pool::new(store, creds);
    pool.teams_test.at = Some((server.base.clone(), Box::new(move || Box::new(AtDesk(desk.clone())))));
    let mut seen: Vec<model::Event> = Vec::new();
    let mut hear_until = |pool: &crate::worker::Pool, what: &str, done: &dyn Fn(&[model::Event]) -> bool| {
        let until = Instant::now() + WAIT;
        while !done(&seen) {
            assert!(Instant::now() < until, "{what} never came: {seen:?}");
            seen.extend(
                pool.wait(Duration::from_millis(20)).into_iter().filter_map(|e| if let Event::Teams { event } = e { Some(event) } else { None }),
            );
        }
    };
    pool.submit(Any::Teams { job: Job::SignIn { client_id: CLIENT.into(), tenant: "organizations".into(), meetings: false, leave: false } });
    hear_until(&pool, "the first list", &|e| said(e, &Status::UpToDate));
    pool.submit(Any::WorkOffline { on: true });
    hear_until(&pool, "offline", &|e| said(e, &Status::Offline));
}

/// Final review M4: a newer refresh token handed with a renewal is kept in the keychain, whatever
/// the keychain held at that moment.
#[test]
fn a_rotated_sign_in_is_kept_in_the_keychain() {
    let server = serve_teams(one_chat());
    let (mut w, desk, seen, creds) = by_hand(&server, grant(Some(TENANT)));
    let t0 = Instant::now();
    w.job(Job::SignIn { client_id: CLIENT.into(), tenant: "organizations".into(), meetings: false, leave: false });
    turn_until(&mut w, t0, "the account", |_| account(&teams_of(&seen)).is_some());
    // The keychain lost its entry meanwhile; the next request's token is refused, and renewed.
    creds.delete_secret(&keyring(), REFRESH_KEY);
    *desk.rotate.lock().unwrap() = Some("rotated-0002".into());
    server.data.lock().unwrap().teams.as_mut().unwrap().refuse_once = Some("chats");
    for i in 1..=300 {
        w.turn(t0 + Duration::from_millis(100 * i));
    }
    assert_eq!(desk.renewed.load(Ordering::SeqCst), 1);
    assert_eq!(creds.get_secret(&keyring(), REFRESH_KEY).as_deref().map(String::as_str), Some("rotated-0002"));
}
