// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The worker pool over the fake IMAP and ManageSieve servers: automatic replies and rules kept
//! in the account's Sieve script, and the scripts of other programs read as their rules.

use super::*;
use quatrelle_model::organize::RulePart;

#[test]
fn mailbox_settings_over_imap_and_managesieve() {
    let st = State::new();
    st.lock().unwrap().mailbox("Archive").unwrap().msgs.push(Msg {
        uid: 1,
        flags: Vec::new(),
        raw: b"Subject: old

x"
        .to_vec(),
        modseq: 1,
        received: RECEIVED,
    });
    st.lock().unwrap().mailbox("Archive").unwrap().uid_next = 2;
    let imap_port = serve_tcp(&st);
    let (sieve_port, sieve) = crate::sieve::tests::serve(crate::sieve::tests::Fake {
        scripts: Vec::new(),
        active: None,
        sieve: "fileinto vacation date relational include",
        log: Vec::new(),
        ..Default::default()
    });
    let store = store("mailbox");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.sieve_port = sieve_port;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(seen.iter().any(|e| matches!(e, Event::Quota { limit: 1_048_576, used, .. } if *used >= 1024)), "GETQUOTAROOT, in bytes");

    pool.submit(Job::GetVacation { account: "a1".into() });
    until(&pool, "replies read", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if !v.enabled));
    let away = quatrelle_model::job::Vacation { enabled: true, subject: "Away".into(), text: "Back soon".into(), ..Default::default() };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: away.clone() });
    until(&pool, "replies on", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if *v == away));
    assert_eq!(sieve.lock().unwrap().active.as_deref(), Some(crate::sieve::SCRIPT));

    // Emptying a folder removes what isn't downloaded too.
    pool.submit(Job::Apply { account: "a1".into(), op: Op::EmptyFolder { path: "Archive".into() } });
    let end = Instant::now() + Duration::from_secs(10);
    while !st.lock().unwrap().mailbox("Archive").unwrap().msgs.is_empty() {
        assert!(Instant::now() < end, "never emptied");
        std::thread::sleep(Duration::from_millis(50));
    }
    pool.submit(Job::Remove { account: "a1".into() });
    // An offline account answers at once.
    pool.submit(Job::GetVacation { account: "a1".into() });
    until(&pool, "offline answer", |e| matches!(e, Event::Vacation { vacation: None, error: Some(_), .. }));
    let _ = std::fs::remove_dir_all(store.root());
}

/// An IMAP account's rules go to its Sieve script: the rule as Sieve, the automatic replies
/// it already held kept (answering the account's other address too, issue #330), and the id the
/// script keeps for each rule coming back.
#[test]
fn rules_reach_an_imap_accounts_sieve_script() {
    let st = State::new();
    st.lock().unwrap().mailbox("Archive").unwrap();
    let imap_port = serve_tcp(&st);
    let (sieve_port, sieve) = crate::sieve::tests::serve(crate::sieve::tests::Fake {
        // A script of the user's own, which ours leaves to them.
        scripts: vec![("filters".into(), "require \"fileinto\";".into())],
        active: None,
        sieve: "fileinto imap4flags vacation include",
        log: Vec::new(),
        ..Default::default()
    });
    let store = store("sieve-rules");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.sieve_port = sieve_port;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        send_from: vec!["Studio <Hello@studio.example>".into()],
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let away = quatrelle_model::job::Vacation { enabled: true, text: "Back soon".into(), ..Default::default() };
    pool.submit(Job::SetVacation { account: "a1".into(), vacation: away.clone() });
    until(&pool, "replies on", |e| matches!(e, Event::Vacation { vacation: Some(v), error: None, .. } if *v == away));
    let addresses = r#"vacation :days 7 :addresses ["me@studio.example", "hello@studio.example"] "Back soon";"#;
    {
        let f = sieve.lock().unwrap();
        let script = &f.scripts.iter().find(|(n, _)| n == crate::sieve::SCRIPT).expect("our script is written").1;
        assert!(script.contains(addresses), "{script}");
    }
    use quatrelle_model::organize::{Condition, Rule, RuleAction};
    let rule = Rule {
        name: "Invoices".into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: vec![Condition::Subject("invoice".into())],
        match_all: true,
        actions: vec![RuleAction::MoveTo("Archive".into()), RuleAction::MarkRead],
        stop: true,
        server: true,
        remote_id: None,
        priority: None,
        refused: None,
        ..Default::default()
    };
    pool.submit(Job::SetServerRules {
        account: "a1".into(),
        rules: vec![rule.clone()],
        delete: Vec::new(),
        categories: Vec::new(),
        order: Vec::new(),
        change: 1,
    });
    let seen = until(&pool, "rules written", |e| matches!(e, Event::ServerRules { ids, error: None, .. } if !ids.is_empty()));
    let ids = seen
        .into_iter()
        .find_map(|e| match e {
            Event::ServerRules { ids, .. } => Some(ids),
            _ => None,
        })
        .unwrap_or_default();
    assert_eq!(ids.len(), 1, "one id for the one rule: {ids:?}");
    {
        let f = sieve.lock().unwrap();
        let script = &f.scripts.iter().find(|(n, _)| n == crate::sieve::SCRIPT).expect("our script is written").1;
        assert!(script.contains("if header :contains \"subject\" \"invoice\" {"), "{script}");
        assert!(script.contains("fileinto \"Archive\";"), "{script}");
        assert!(script.contains("addflag \"\\\\Seen\";"), "{script}");
        assert!(script.contains(addresses), "the automatic replies it held are kept, for every address: {script}");
        assert_eq!(f.active.as_deref(), Some(crate::sieve::SCRIPT));
    }
    // What the server keeps is read back: our rule by the id the script holds for it, and
    // the user's own script as a rule Quatrelle didn't make.
    pool.submit(Job::GetServerRules { account: "a1".into(), ours: vec!["sieve:Invoices".into()], categories: Vec::new() });
    let seen = until(&pool, "rules read", |e| matches!(e, Event::ServerRules { error: None, .. } if ids_of(e).len() == 1));
    let read = seen.into_iter().find_map(|e| match e {
        Event::ServerRules { ids, others, cleared, error: None, .. } => Some((ids, others, cleared)),
        _ => None,
    });
    let (ids, others, cleared) = read.unwrap_or_default();
    assert_eq!(ids, vec![("Invoices".to_string(), "sieve:Invoices".to_string())]);
    assert_eq!(
        others.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
        vec!["filters".to_string()],
        "the user's own script is listed, and left alone"
    );
    assert!(cleared.is_empty());
    // The rule turned off: the script keeps the replies and loses the rule.
    pool.submit(Job::SetServerRules {
        account: "a1".into(),
        rules: Vec::new(),
        delete: vec![ids[0].1.clone()],
        categories: Vec::new(),
        order: Vec::new(),
        change: 1,
    });
    until(&pool, "rules removed", |e| matches!(e, Event::ServerRules { ids, error: None, .. } if ids.is_empty()));
    {
        let f = sieve.lock().unwrap();
        let script = &f.scripts.iter().find(|(n, _)| n == crate::sieve::SCRIPT).expect("our script stays").1;
        assert!(!script.contains("fileinto"), "the rule is gone: {script}");
        assert!(script.contains(addresses), "the replies stay: {script}");
        assert_eq!(f.active.as_deref(), Some(crate::sieve::SCRIPT), "still ours, for the replies");
    }
    // A rule turned off here isn't written to the script, and its id still comes back (so
    // it isn't sent again until it changes).
    let off = Rule { enabled: false, ..rule.clone() };
    pool.submit(Job::SetServerRules {
        account: "a1".into(),
        rules: vec![off],
        delete: vec![ids[0].1.clone()],
        categories: Vec::new(),
        order: Vec::new(),
        change: 1,
    });
    let seen = until(&pool, "off rule kept", |e| matches!(e, Event::ServerRules { ids, error: None, .. } if !ids.is_empty()));
    assert!(seen.iter().any(|e| matches!(e, Event::ServerRules { ids, .. } if ids.iter().any(|(_, id)| id == "sieve:Invoices"))));
    {
        let f = sieve.lock().unwrap();
        let script = &f.scripts.iter().find(|(n, _)| n == crate::sieve::SCRIPT).expect("our script stays").1;
        assert!(!script.contains("\"invoice\" {") && !script.contains("fileinto"), "a rule that's off isn't in the script: {script}");
    }
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// A script of the user's own, with real Sieve rules in it, is listed as those rules — runnable,
/// with their conditions and actions in Quatrelle's terms — not just as a name.
#[test]
fn a_foreign_sieve_script_is_listed_as_its_rules() {
    let st = State::new();
    let imap_port = serve_tcp(&st);
    let (sieve_port, _sieve) = crate::sieve::tests::serve(crate::sieve::tests::Fake {
        scripts: vec![(
            "filters".into(),
            "require [\"fileinto\", \"imap4flags\"];\r\nif header :contains \"subject\" \"invoice\" {\r\n    fileinto \"Archive\";\r\n    addflag \"\\\\Seen\";\r\n    stop;\r\n}\r\nif body :contains \"spam\" { discard; }\r\n"
                .into(),
        )],
        active: Some("filters".into()),
        sieve: "fileinto imap4flags",
        log: Vec::new(),
        ..Default::default()
    });
    let store = store("sieve-foreign");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.sieve_port = sieve_port;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: Vec::new() });
    let seen = until(&pool, "rules read", |e| matches!(e, Event::ServerRules { others, error: None, .. } if !others.is_empty()));
    let (_, others, _) = seen
        .into_iter()
        .find_map(|e| match e {
            Event::ServerRules { ids, others, cleared, error: None, .. } => Some((ids, others, cleared)),
            _ => None,
        })
        .unwrap_or_default();
    use quatrelle_model::organize::{Condition, RuleAction};
    assert_eq!(others.len(), 2, "{others:?}");
    let r = &others[0];
    assert_eq!(r.id, "sieve:filters#0");
    assert_eq!(r.name, "filters #0");
    assert!(r.enabled, "the active script's rules are on: {r:?}");
    assert!(r.runnable, "{r:?}");
    let rule = r.rule.as_ref().expect("runnable");
    assert_eq!(rule.conditions, vec![Condition::Subject("invoice".into())]);
    assert_eq!(rule.actions, vec![RuleAction::MoveTo("Archive".into()), RuleAction::MarkRead]);
    assert!(rule.stop);
    assert!(r.summary.then.contains(&RulePart::FileInto("Archive".into())), "{:?}", r.summary);
    // The body test Quatrelle can't say: listed, not runnable, said in words.
    let r1 = &others[1];
    assert!(!r1.runnable && r1.rule.is_none(), "{r1:?}");
    assert!(matches!(&r1.summary.when, RulePart::Word(w) if w == "body"), "{:?}", r1.summary);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A script our active script runs through itself — the one it replaced
/// (`# quatrelle-previous`) or an `include :personal` — is on when ours is the active one:
/// the server runs it too, so its rules are listed as on.
#[test]
fn an_included_script_is_on_when_ours_is_active() {
    let st = State::new();
    let imap_port = serve_tcp(&st);
    let (sieve_port, _sieve) = crate::sieve::tests::serve(crate::sieve::tests::Fake {
        scripts: vec![
            (
                crate::sieve::SCRIPT.into(),
                "require [\"include\"];\r\n# quatrelle-previous old\r\ninclude :personal \"filters\";\r\nif header :contains \"subject\" \"ours\" { keep; }\r\n".into(),
            ),
            ("filters".into(), "if header :contains \"subject\" \"invoice\" { addflag \"\\Flagged\"; }\r\n".into()),
            ("old".into(), "if header :contains \"subject\" \"legacy\" { addflag \"\\Flagged\"; }\r\n".into()),
            ("off".into(), "if header :contains \"subject\" \"off\" { addflag \"\\Flagged\"; }\r\n".into()),
        ],
        active: Some(crate::sieve::SCRIPT.into()),
        sieve: "fileinto imap4flags include",
        log: Vec::new(),
        ..Default::default()
    });
    let store = store("sieve-included");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.sieve_port = sieve_port;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: Vec::new() });
    let seen = until(&pool, "rules read", |e| matches!(e, Event::ServerRules { others, error: None, .. } if others.len() >= 3));
    let (_, others, _) = seen
        .into_iter()
        .find_map(|e| match e {
            Event::ServerRules { ids, others, cleared, error: None, .. } if others.len() >= 3 => Some((ids, others, cleared)),
            _ => None,
        })
        .unwrap_or_default();
    let by_id = |id: &str| others.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("{id} in {others:?}"));
    assert!(by_id("sieve:filters#0").enabled, "included by ours: {others:?}");
    assert!(by_id("sieve:old#0").enabled, "the one ours replaced: {others:?}");
    assert!(!by_id("sieve:off#0").enabled, "not included, not active: {others:?}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server that lists a great many scripts can't make Quatrelle read them all at once: past
/// the cap, the rest stay one entry each, named as they are.
#[test]
fn the_foreign_scripts_read_are_capped() {
    let st = State::new();
    let imap_port = serve_tcp(&st);
    let scripts: Vec<(String, String)> = (0..100).map(|i| (format!("s{i:02}"), "require \"fileinto\";\r\n".to_string())).collect();
    let (sieve_port, sieve) =
        crate::sieve::tests::serve(crate::sieve::tests::Fake { scripts, active: None, sieve: "fileinto", log: Vec::new(), ..Default::default() });
    let store = store("sieve-capped");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.sieve_port = sieve_port;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: Vec::new() });
    let seen = until(&pool, "rules read", |e| matches!(e, Event::ServerRules { others, error: None, .. } if others.len() == 100));
    let (_, others, _) = seen
        .into_iter()
        .find_map(|e| match e {
            Event::ServerRules { ids, others, cleared, error: None, .. } if others.len() == 100 => Some((ids, others, cleared)),
            _ => None,
        })
        .unwrap_or_default();
    assert_eq!(others.len(), 100, "every script stays listed: {others:?}");
    let gets = sieve
        .lock()
        .unwrap()
        .log
        .iter()
        .filter(|l| l.to_ascii_uppercase().starts_with("GETSCRIPT") && !l.contains(&format!("\"{}\"", crate::sieve::SCRIPT)))
        .count();
    assert!(gets <= 64, "the foreign scripts read are capped: GETSCRIPT x{gets}");
    // The ones past the cap are one named entry each, with no summary of their own.
    assert!(others.iter().all(|r| matches!(&r.summary.when, RulePart::Word(w) if w.is_empty()) && r.summary.then.is_empty()), "{others:?}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A foreign script the server lists but won't give (GETSCRIPT refused, or past the read cap)
/// is listed as one entry: its name is cleaned where it's shown (no bidi override or control
/// character reaches the screen), and its id keeps the name exactly as the server has it.
#[test]
fn an_unread_foreign_scripts_name_is_cleaned() {
    let st = State::new();
    let imap_port = serve_tcp(&st);
    let evil = "evil\u{202E}scr\u{7}ipt";
    let (sieve_port, _sieve) = crate::sieve::tests::serve(crate::sieve::tests::Fake {
        scripts: vec![(evil.to_string(), "require \"fileinto\";".into())],
        refuse: vec![evil.to_string()],
        active: None,
        sieve: "fileinto imap4flags",
        log: Vec::new(),
    });
    let store = store("sieve-unread-script");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.sieve_port = sieve_port;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: Vec::new() });
    let seen = until(&pool, "rules read", |e| matches!(e, Event::ServerRules { error: None, .. }));
    let others = seen
        .into_iter()
        .find_map(|e| match e {
            Event::ServerRules { others, .. } => Some(others),
            _ => None,
        })
        .unwrap_or_default();
    assert_eq!(others.len(), 1, "{others:?}");
    let is_spoof = |c: char| c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    assert!(!others[0].name.chars().any(is_spoof), "the name shown is clean: {:?}", others[0].name);
    assert_eq!(others[0].name, "evilscript", "cleaned and capped as shown");
    assert_eq!(others[0].id, format!("sieve:{evil}"), "the id keeps the server's exact name");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// The account's categories go to the read too: a foreign script's `addflag` of one of their
/// keywords is read as the category it is, and the rule is runnable here (the write path
/// already had them).
#[test]
fn foreign_rules_read_with_the_accounts_categories() {
    let st = State::new();
    let imap_port = serve_tcp(&st);
    let (sieve_port, _sieve) = crate::sieve::tests::serve(crate::sieve::tests::Fake {
        scripts: vec![("work".into(), "if header :contains \"subject\" \"invoice\" { addflag \"Work\"; }".into())],
        active: Some("work".into()),
        sieve: "fileinto imap4flags",
        log: Vec::new(),
        ..Default::default()
    });
    let store = store("sieve-rules-categories");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.sieve_port = sieve_port;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: vec![("Work".to_string(), "Work".to_string())] });
    let seen = until(&pool, "rules read", |e| matches!(e, Event::ServerRules { error: None, .. }));
    let others = seen
        .into_iter()
        .find_map(|e| match e {
            Event::ServerRules { others, .. } => Some(others),
            _ => None,
        })
        .unwrap_or_default();
    assert_eq!(others.len(), 1, "{others:?}");
    let r = &others[0];
    assert!(r.runnable, "the keyword is a category of the account, so Quatrelle can say the rule: {r:?}");
    assert!(
        r.rule
            .as_ref()
            .is_some_and(|rule| rule.actions.iter().any(|a| matches!(a, quatrelle_model::organize::RuleAction::Categorize(c) if c == "Work"))),
        "{r:?}"
    );
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// Issue #243, as on Mailcow: SOGo's "Manage everything in SOGo" made its own script the one
/// that runs, its automatic reply on. The worker reads that reply as SOGo's, says Quatrelle's
/// rules don't run, refuses a reply of Quatrelle's beside SOGo's (nothing written), and, asked,
/// makes Quatrelle's rules run again with SOGo's filters included.
#[test]
fn another_programs_reply_is_shown_and_never_doubled() {
    use quatrelle_model::organize::{Condition, Rule, RuleAction};
    let st = State::new();
    let imap_port = serve_tcp(&st);
    let (sieve_port, sieve) =
        crate::sieve::tests::serve(crate::sieve::tests::Fake { sieve: "fileinto imap4flags vacation include", ..Default::default() });
    let store = store("sieve-theirs");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.sieve_port = sieve_port;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let rule = Rule {
        name: "Shop".into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: vec![Condition::From("orders@shop.example".into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        stop: false,
        server: true,
        remote_id: None,
        priority: None,
        refused: None,
        ..Default::default()
    };
    let set = || Job::SetServerRules {
        account: "a1".into(),
        rules: vec![rule.clone()],
        delete: Vec::new(),
        categories: Vec::new(),
        order: Vec::new(),
        change: 1,
    };
    pool.submit(set());
    until(&pool, "ours run", |e| matches!(e, Event::RulesNotRunning { not_running: false, .. }));
    // SOGo takes over.
    {
        let mut s = sieve.lock().unwrap();
        let sogo = "require [\"vacation\"];\r\nvacation :days 7 :addresses [\"me@studio.example\"] :subject \"Away\" \"Back on Monday.\";\r\n";
        s.scripts.push(("sogo".into(), sogo.into()));
        s.active = Some("sogo".into());
    }
    let vacation = |pool: &mut crate::worker::Pool, job: Job| {
        pool.submit(job);
        let seen = until(pool, "the replies", |e| matches!(e, Event::Vacation { .. }));
        match seen.into_iter().rev().find(|e| matches!(e, Event::Vacation { .. })) {
            Some(Event::Vacation { vacation, error, .. }) => (vacation, error),
            _ => (None, None),
        }
    };
    let (v, error) = vacation(&mut pool, Job::GetVacation { account: "a1".into() });
    let v = v.unwrap_or_else(|| panic!("{error:?}"));
    assert_eq!((v.enabled, v.subject.as_str(), v.text.as_str()), (true, "Away", "Back on Monday."));
    assert_eq!((v.sent_by.as_deref(), v.instead.as_deref()), (Some("sogo"), Some("sogo")));
    pool.submit(Job::GetServerRules { account: "a1".into(), ours: vec!["sieve:Shop".into()], categories: Vec::new() });
    until(&pool, "ours don't run", |e| matches!(e, Event::RulesNotRunning { not_running: true, .. }));

    // A reply of Quatrelle's own beside SOGo's: refused, nothing changed.
    let away = quatrelle_model::job::Vacation { enabled: true, text: "Out".into(), ..Default::default() };
    let (_, error) = vacation(&mut pool, Job::SetVacation { account: "a1".into(), vacation: away });
    assert!(error.as_deref().is_some_and(|e| e.contains("one at a time")), "{error:?}");
    assert_eq!(sieve.lock().unwrap().active.as_deref(), Some("sogo"));

    // Run again: ours runs, SOGo's included; its reply is still the one shown.
    pool.submit(set());
    until(&pool, "ours run again", |e| matches!(e, Event::RulesNotRunning { not_running: false, .. }));
    {
        let f = sieve.lock().unwrap();
        let ours = f.scripts.iter().find(|(n, _)| n == crate::sieve::SCRIPT).map(|(_, s)| s.clone()).unwrap_or_default();
        assert!(ours.contains("include :personal \"sogo\";") && !ours.contains("vacation :days"), "{ours}");
        assert_eq!(f.active.as_deref(), Some(crate::sieve::SCRIPT));
        assert!(f.scripts.iter().any(|(n, s)| n == "sogo" && s.contains("Back on Monday.")), "SOGo's script untouched");
    }
    let (v, _) = vacation(&mut pool, Job::GetVacation { account: "a1".into() });
    let v = v.unwrap_or_default();
    assert_eq!((v.enabled, v.sent_by.as_deref(), v.instead.as_deref()), (true, Some("sogo"), None));
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}
