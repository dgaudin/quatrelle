// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An organisation that turned sending over SMTP off (Microsoft's 535 5.7.139, issue #403): the
//! refusal is said as such and the message waits in the Outbox, no password asked for. Moving the
//! account to Microsoft Graph takes what waits along, a message being sent as it moves included:
//! each goes once, through Graph, none by SMTP.

use super::*;
use crate::protocols::smtp::tests::{Heard, scripted_heard};
use quatrelle_model::{MICROSOFT_SMTP_CLOSED, Security, ServerConfig};

/// Microsoft's answer to a sign-in to send where the organisation turned SMTP off.
fn smtp_off(command: &str) -> &'static str {
    match command.split(' ').next().unwrap_or_default() {
        "EHLO" => "250-scripted.example\r\n250 AUTH PLAIN\r\n",
        "AUTH" => {
            "535 5.7.139 Authentication unsuccessful, SmtpClientAuthentication is disabled for the Tenant. Visit https://aka.ms/smtp_auth_disabled for more information.\r\n"
        }
        "QUIT" => "221 2.0.0 closing\r\n",
        _ => "250 2.0.0 fine\r\n",
    }
}

/// A wrong password, the other 535.
fn wrong_password(command: &str) -> &'static str {
    match command.split(' ').next().unwrap_or_default() {
        "EHLO" => "250-scripted.example\r\n250 AUTH PLAIN\r\n",
        "AUTH" => "535 5.7.8 Username and Password not accepted\r\n",
        "QUIT" => "221 2.0.0 closing\r\n",
        _ => "250 2.0.0 fine\r\n",
    }
}

/// Account a1 on the fake IMAP server, sending through `smtp`.
fn account(imap: u16, smtp: u16) -> AccountConfig {
    AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: smtp, security: Security::None },
        ..Default::default()
    }
}

fn mail(account: &str, id: u64) -> Job {
    let raw =
        format!("From: me@studio.example\r\nTo: ana@contoso.example\r\nSubject: Lunch {id}\r\nMessage-ID: <{id}@studio.example>\r\n\r\nAt one?\r\n");
    Job::Send {
        options: Default::default(),
        account: account.into(),
        id,
        raw: raw.into_bytes(),
        from: "me@studio.example".into(),
        recipients: vec!["ana@contoso.example".into()],
        sent_folder: Some("Sent".into()),
    }
}

/// What the pool says until `done` holds for what it said (20 seconds at most).
fn said_until(pool: &Pool, seen: &mut Vec<Event>, what: &str, done: &dyn Fn(&[Event]) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(seen) {
        assert!(Instant::now() < end, "timed out waiting for {what}; saw {seen:?}");
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            seen.push(e);
        }
    }
}

fn asked_password(seen: &[Event]) -> bool {
    seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }))
}

/// Account a1 started on the fake IMAP server, sending through a scripted SMTP one.
fn started(script: fn(&str) -> &'static str) -> (Pool, Store, Heard, Vec<Event>) {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (smtp, heard) = scripted_heard(script);
    let store = Store::failing();
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::Start { account: account(imap, smtp), password: Some(Secret::from("pw")) });
    let mut seen = Vec::new();
    said_until(&pool, &mut seen, "online", &|s| s.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. })));
    (pool, store, heard, seen)
}

/// Sending turned off: said as such, the message kept in the Outbox, no password asked for, and
/// the next round says the same. A wrong password is still a refused sign-in.
#[test]
fn sending_turned_off_is_said_and_no_password_is_asked() {
    for (script, off) in [(smtp_off as fn(&str) -> &'static str, true), (wrong_password, false)] {
        let (mut pool, store, heard, mut seen) = started(script);
        pool.submit(mail("a1", 7));
        said_until(&pool, &mut seen, "queued", &|s| s.iter().any(|e| matches!(e, Event::Queued { id: 7, .. })));
        pool.submit(Job::FlushOutbox { account: "a1".into() });
        said_until(&pool, &mut seen, "queued again", &|s| s.iter().filter(|e| matches!(e, Event::Queued { id: 7, .. })).count() == 2);
        for e in &seen {
            if let Event::Queued { error, .. } = e {
                assert_eq!(error.starts_with(MICROSOFT_SMTP_CLOSED), off, "{error}");
                assert_eq!(error.starts_with("sign-in failed"), !off, "{error}");
                assert!(!off || error.contains("SmtpClientAuthentication"), "Microsoft's words: {error}");
            }
        }
        assert!(!asked_password(&seen), "off {off}: {seen:?}");
        let waiting = store.outbox("a1");
        assert_eq!(waiting.iter().map(|i| i.id).collect::<Vec<_>>(), [7], "off {off}");
        assert_eq!(waiting.first().and_then(|i| i.error.as_deref()).is_some_and(|e| e.starts_with(MICROSOFT_SMTP_CLOSED)), off);
        assert_eq!(heard.messages(), 0);
        pool.submit(Job::Remove { account: "a1".into() });
    }
}

/// Mail handed to an account's connection that stops before sending it (the account moving to
/// Graph, its settings changed) is kept in the Outbox and said so: it was dropped, its window
/// waiting for news of it, and nothing left to send.
#[test]
fn mail_handed_to_a_connection_that_stops_is_kept() {
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let (tx, rx) = mpsc::channel();
    tx.send(mail("a1", 9)).unwrap();
    drop(tx);
    let w = Worker::new(account(1, 1), Auth::held("pw", None), store.clone(), pool.sink.clone(), SyncOptions::default());
    w.run(rx);
    assert_eq!(store.outbox("a1").iter().map(|i| i.id).collect::<Vec<_>>(), [9], "lost");
    let seen = pool.poll();
    assert!(seen.iter().any(|e| matches!(e, Event::Queued { id: 9, .. })), "{seen:?}");
}

/// The account moves to Graph (a2) with two messages SMTP refused waiting and a third being sent
/// as it moves: once a1's connections are over, all three are in a2's Outbox, a1's files and
/// password gone; a2 sends each once through Graph, none by SMTP.
#[test]
fn moving_to_graph_takes_the_outbox_along_each_message_sent_once() {
    use crate::fakes::fake_graph::{self, TOKEN};
    let (mut pool, store, heard, mut seen) = started(smtp_off);
    pool.submit(mail("a1", 7));
    said_until(&pool, &mut seen, "queued", &|s| s.iter().any(|e| matches!(e, Event::Queued { id: 7, .. })));
    let raw = b"From: me@studio.example\r\nTo: ana@contoso.example\r\nSubject: Lunch 8\r\n\r\nAt two?\r\n";
    let item = OutboxItem { id: 8, from: "me@studio.example".into(), recipients: vec!["ana@contoso.example".into()], ..Default::default() };
    store.outbox_add("a1", &item, raw).unwrap();
    // Sent as the account moves.
    pool.submit(mail("a1", 9));
    pool.submit(Job::HandOverOutbox { from: "a1".into(), to: "a2".into() });
    let mut d = fake_graph::Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.folder("Sent Items", None, Some("sentitems"));
    let graph = fake_graph::serve(d);
    let a2 = AccountConfig { id: "a2".into(), email: "me@studio.example".into(), graph: Some(graph.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account: a2, password: Some(Secret::from(TOKEN)) });
    said_until(&pool, &mut seen, "handed over", &|s| s.iter().any(|e| matches!(e, Event::OutboxHandedOver { .. })));
    let handed = seen.iter().find_map(|e| match e {
        Event::OutboxHandedOver { account, from, moved, error } => Some((account.clone(), from.clone(), *moved, error.clone())),
        _ => None,
    });
    assert_eq!(handed, Some(("a2".into(), "a1".into(), 3, None)), "{seen:?}");
    assert!(!seen.iter().any(|e| matches!(e, Event::SendFailed { .. })), "{seen:?}");
    assert!(seen.iter().any(|e| matches!(e, Event::Queued { id: 9, .. })), "the one being sent: {seen:?}");
    assert!(store.outbox("a1").is_empty(), "{:?}", store.outbox("a1"));
    assert!(store.account_files("a1", "outbox").unwrap_or_default().is_empty(), "a1's files left");
    assert!(pool.creds.get(&account(0, 0)).is_none(), "a1's password kept");
    pool.submit(Job::FlushOutbox { account: "a2".into() });
    let sent = || graph.data.lock().unwrap().sent.len();
    let end = Instant::now() + Duration::from_secs(20);
    while sent() < 3 || !store.outbox("a2").is_empty() {
        assert!(Instant::now() < end, "sent {}: {seen:?}", sent());
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            seen.push(e);
        }
    }
    // Asked again, and a while for anything to go twice.
    pool.submit(Job::FlushOutbox { account: "a2".into() });
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            seen.push(e);
        }
    }
    assert_eq!(sent(), 3, "sent twice through Graph");
    let mut subjects: Vec<String> = graph
        .data
        .lock()
        .unwrap()
        .sent
        .iter()
        .filter_map(|raw| String::from_utf8_lossy(raw).lines().find_map(|l| l.strip_prefix("Subject: ").map(str::to_string)))
        .collect();
    subjects.sort();
    assert_eq!(subjects, ["Lunch 7", "Lunch 8", "Lunch 9"]);
    assert_eq!(heard.messages(), 0, "sent by SMTP");
    pool.submit(Job::Remove { account: "a2".into() });
}

/// The account moving to Graph keeps what the keychain holds of its certificates and OpenPGP
/// keys, and the drafts kept on this computer for its server (upstream 2895c556f: forgotten with
/// the account it was): written for the account it becomes, then the old one's entries gone;
/// the drafts to be filed in the new account's Drafts, replacing nothing on the old server.
#[test]
fn moving_to_graph_carries_the_keys_and_the_drafts_kept_here() {
    let store = Store::memory();
    let creds = Arc::new(MemoryCredentials::default());
    let (a1, a2) = (AccountConfig { id: "a1".into(), ..Default::default() }, AccountConfig { id: "a2".into(), ..Default::default() });
    let kept =
        [("smime", "certificate"), ("smime.older", r#"["AB:12"]"#), ("smime.older.ab12", "older"), ("pgp", r#"["CD34"]"#), ("pgp.cd34", "key")];
    for (what, secret) in kept {
        creds.set_secret(&a1, what, secret).unwrap();
    }
    let replaced = quatrelle_model::MessageKey { account: "a1".into(), folder: "Drafts".into(), validity: 1, uid: 4 };
    let draft = b"Message-ID: <d1@example.org>\r\nSubject: Plan\r\n\r\nThe plan\r\n".to_vec();
    keep_draft(&store, "a1", "Drafts", Some(replaced), draft.clone()).unwrap();
    let mut pool = Pool::new(store.clone(), creds.clone());
    pool.submit(Job::HandOverOutbox { from: "a1".into(), to: "a2".into() });
    let handed = crate::worker::pgp::tests::answer(&pool, |e| matches!(e, Event::OutboxHandedOver { .. }));
    assert!(matches!(&handed, Event::OutboxHandedOver { error: None, .. }), "{handed:?}");
    for (what, secret) in kept {
        assert_eq!(creds.get_secret(&a2, what).as_deref().map(String::as_str), Some(secret), "{what} not carried");
        assert!(creds.get_secret(&a1, what).is_none(), "{what} left under the old id");
    }
    let pending: Vec<PendingDraft> = store.load_account_doc("a2", PENDING_DRAFTS).unwrap();
    assert!(matches!(pending.as_slice(), [d] if d.raw == draft && d.replaces.is_none() && d.folder == "Drafts"), "the draft kept here");
}
