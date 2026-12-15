// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's Nextcloud server: its address kept, its sign-in asked and answered, checked as
//! the session opens, and the typed password kept from agents and from every file.

use quatrelle_model::{NextcloudCaps, NextcloudError};

use super::*;

const SERVER: &str = "https://cloud.example.org";
const TYPED: &str = "hunter2-typed";

fn nextcloud_jobs(s: &mut Session) -> Vec<Job> {
    s.take_jobs()
        .into_iter()
        .filter(|j| {
            matches!(
                j,
                Job::NextcloudCheck { .. }
                    | Job::NextcloudSignIn { .. }
                    | Job::NextcloudCancelSignIn { .. }
                    | Job::NextcloudSignInPassword { .. }
                    | Job::NextcloudSignOut { .. }
            )
        })
        .collect()
}

fn config(s: &Session) -> quatrelle_model::AccountConfig {
    s.account("sample").unwrap().config.clone()
}

/// The sample with the Nextcloud server at [`SERVER`], nothing asked of it yet.
fn with_server(name: &str) -> Session {
    let mut s = sample_session(name);
    s.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    s.take_jobs();
    s
}

/// The next session over the same cache.
fn reopened(s: &Session) -> Session {
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0))
}

/// Every file under `dir`, read as bytes.
fn files_under(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else if let Ok(bytes) = std::fs::read(&path) {
            out.push((path, bytes));
        }
    }
    out
}

#[test]
fn nextcloud_settings_refuse_a_plain_http_server() {
    let mut s = sample_session("nextcloud-settings");
    for bad in [
        "http://cloud.example.org",
        "HTTP://cloud.example.org/",
        "cloud.example.org",
        "https://ana:pw@cloud.example.org",
        "https://cloud.example.org/?x=1",
        "not an address",
    ] {
        let r = s.run("nextcloud.settings", &json!({"account": "sample", "server": bad}));
        assert!(matches!(r, Err(CmdError::Params(_))), "{bad}: {r:?}");
    }
    let said = s.run("nextcloud.settings", &json!({"account": "sample", "server": "http://cloud.example.org"})).unwrap_err().to_string();
    assert!(said.contains("https://"), "said in words: {said}");
    // A password typed into the address isn't said back, over http or https.
    for with_password in ["https://ana:hunter2-in-url@cloud.example.org", "http://ana:hunter2-in-url@cloud.example.org"] {
        let said = s.run("nextcloud.settings", &json!({"account": "sample", "server": with_password})).unwrap_err().to_string();
        assert!(!said.contains("hunter2-in-url"), "said back: {said}");
    }
    assert!(s.run("nextcloud.settings", &json!({"account": "nobody", "server": SERVER})).is_err());
    assert!(s.run("nextcloud.settings", &json!({"account": "sample"})).is_err(), "no server given");
    assert_eq!(config(&s).nextcloud, None);
    assert!(nextcloud_jobs(&mut s).is_empty(), "nothing asked of a server refused");

    // An https address is kept as its base, and the server is asked what it offers.
    s.run("nextcloud.settings", &json!({"account": "sample", "server": " https://Cloud.Example.org/ "})).unwrap();
    assert_eq!(config(&s).nextcloud.as_deref(), Some(SERVER));
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudCheck { account: config(&s) }]);
    // Kept for the next run, whose start asks it again.
    let mut next = reopened(&s);
    assert_eq!(next.account("sample").unwrap().config.nextcloud.as_deref(), Some(SERVER));
    assert_eq!(nextcloud_jobs(&mut next), [Job::NextcloudCheck { account: config(&s) }]);
    done(s);
}

#[test]
fn signing_in_keeps_the_user_and_checks_the_server() {
    let mut s = with_server("nextcloud-sign-in");
    assert!(matches!(s.run("nextcloud.signIn", &json!({"account": "nobody"})), Err(CmdError::Params(_))));
    s.run("nextcloud.signIn", &json!({"account": "sample"})).unwrap();
    assert!(s.nextcloud_of("sample").is_some_and(|n| n.signing_in));
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudSignIn { account: config(&s) }]);
    assert!(matches!(s.run("nextcloud.signIn", &json!({"account": "sample"})), Err(CmdError::Disabled(_))), "already waiting for the browser");

    // Done in the browser: who it is is kept, and the server is asked what it offers.
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    let n = s.nextcloud_of("sample").cloned().unwrap();
    assert!(!n.signing_in && n.error.is_none());
    assert_eq!(config(&s).nextcloud_user.as_deref(), Some("ana"));
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudCheck { account: config(&s) }]);
    let caps = NextcloudCaps { talk: true, event_rooms: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps.clone()), error: None, token_user: None });
    assert_eq!(s.nextcloud_of("sample").and_then(|n| n.caps.clone()), Some(caps.clone()));
    assert_eq!(reopened(&s).account("sample").unwrap().config.nextcloud_user.as_deref(), Some("ana"), "kept for the next run");

    // A sign-in refused says why, and keeps who was signed in before.
    s.run("nextcloud.signIn", &json!({"account": "sample"})).unwrap();
    let refused = NextcloudError::Failed("The sign-in wasn't finished in the browser in time; try again".into());
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: None, error: Some(refused.clone()) });
    let n = s.nextcloud_of("sample").cloned().unwrap();
    assert_eq!((n.signing_in, n.error), (false, Some(refused)));
    assert_eq!(config(&s).nextcloud_user.as_deref(), Some("ana"));
    assert!(nextcloud_jobs(&mut s).iter().all(|j| matches!(j, Job::NextcloudSignIn { .. })), "nothing checked after a refusal");
    // An answer for an account gone keeps nothing and fails nothing: a sign-in it made is undone
    // at its server.
    s.apply(Event::NextcloudSignedIn { account: "nobody".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    s.apply(Event::NextcloudChecked { account: "nobody".into(), caps: Some(caps), error: None, token_user: None });
    s.apply(Event::NextcloudSignedOut { account: "nobody".into(), error: None });
    assert!(s.nextcloud_of("nobody").is_none());
    let undone = quatrelle_model::AccountConfig {
        id: "nobody".into(),
        nextcloud: Some(SERVER.into()),
        nextcloud_user: Some("ana".into()),
        ..quatrelle_model::AccountConfig::default()
    };
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudSignOut { account: undone }]);
    done(s);
}

#[test]
fn cancelling_a_sign_in_stops_waiting_at_once() {
    let mut s = with_server("nextcloud-cancel");
    s.run("nextcloud.signIn", &json!({"account": "sample"})).unwrap();
    nextcloud_jobs(&mut s);
    // The worker answers nothing for a sign-in given up: the session stops waiting itself.
    s.run("nextcloud.cancelSignIn", &json!({"account": "sample"})).unwrap();
    assert!(s.nextcloud_of("sample").is_some_and(|n| !n.signing_in));
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudCancelSignIn { account: "sample".into() }]);
    s.run("nextcloud.signIn", &json!({"account": "sample"})).unwrap();
    assert_eq!(nextcloud_jobs(&mut s).len(), 1, "asked again at once");
    done(s);
}

#[test]
fn signing_out_forgets_the_user_here_whatever_the_server_says() {
    let mut s = with_server("nextcloud-sign-out");
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    s.apply(Event::NextcloudChecked {
        account: "sample".into(),
        caps: Some(NextcloudCaps { talk: true, event_rooms: false, ..Default::default() }),
        error: None,
        token_user: None,
    });
    let signed_in = config(&s);
    nextcloud_jobs(&mut s);
    s.run("nextcloud.signOut", &json!({"account": "sample"})).unwrap();
    // The worker gets who it was, to revoke the app password; here it's gone at once.
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudSignOut { account: signed_in }]);
    assert_eq!(config(&s).nextcloud_user, None);
    assert_eq!(config(&s).nextcloud.as_deref(), Some(SERVER), "the server stays");
    assert!(s.nextcloud_of("sample").is_some_and(|n| n.caps.is_none()));
    assert_eq!(reopened(&s).account("sample").unwrap().config.nextcloud_user, None);
    // The server couldn't be told: said, and still forgotten here.
    s.apply(Event::NextcloudSignedOut { account: "sample".into(), error: Some(NextcloudError::SignIn) });
    assert_eq!(s.nextcloud_of("sample").and_then(|n| n.error.clone()), Some(NextcloudError::SignIn));
    assert_eq!(config(&s).nextcloud_user, None);
    done(s);
}

#[test]
fn removing_or_changing_the_server_signs_out_of_the_old_one() {
    let mut s = with_server("nextcloud-remove");
    // Not signed in: nothing to sign out of.
    s.run("nextcloud.settings", &json!({"account": "sample", "server": ""})).unwrap();
    assert_eq!(config(&s).nextcloud, None);
    assert!(nextcloud_jobs(&mut s).is_empty());
    // Signed in: the old server's app password is revoked and forgotten.
    s.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    nextcloud_jobs(&mut s);
    let old = config(&s);
    s.run("nextcloud.settings", &json!({"account": "sample", "server": "https://talk.example.net"})).unwrap();
    let new = config(&s);
    assert_eq!((new.nextcloud.as_deref(), new.nextcloud_user.as_deref()), (Some("https://talk.example.net"), None));
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudSignOut { account: old }, Job::NextcloudCheck { account: new.clone() }]);
    s.apply(Event::NextcloudSignedOut { account: "sample".into(), error: None });
    // The same server again keeps the sign-in, and is asked again.
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: "https://talk.example.net".into(), user: Some("ana".into()), error: None });
    nextcloud_jobs(&mut s);
    s.run("nextcloud.settings", &json!({"account": "sample", "server": "https://talk.example.net/"})).unwrap();
    assert_eq!(config(&s).nextcloud_user.as_deref(), Some("ana"));
    assert!(matches!(&nextcloud_jobs(&mut s)[..], [Job::NextcloudCheck { .. }]));
    // Removed: signed out of it.
    let signed_in = config(&s);
    s.run("nextcloud.settings", &json!({"account": "sample", "server": ""})).unwrap();
    assert_eq!((config(&s).nextcloud, config(&s).nextcloud_user), (None, None));
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudSignOut { account: signed_in }]);
    assert!(s.nextcloud_of("sample").is_none_or(|n| n.caps.is_none() && !n.signing_in));
    done(s);
}

#[test]
fn removing_the_account_signs_out_of_its_server() {
    let mut s = sample_session("nextcloud-account-gone");
    let id =
        s.run("account.add", &json!({"email": "zoe@studio.example", "local": true, "name": "Zoe"})).unwrap()["account"].as_str().unwrap().to_string();
    s.run("nextcloud.settings", &json!({"account": id, "server": SERVER})).unwrap();
    s.apply(Event::NextcloudSignedIn { account: id.clone(), server: SERVER.into(), user: Some("zoe".into()), error: None });
    let signed_in = s.account(&id).unwrap().config.clone();
    nextcloud_jobs(&mut s);
    s.run("account.remove", &json!({"account": id})).unwrap();
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudSignOut { account: signed_in }], "no app password left behind");
    assert!(s.nextcloud_of(&id).is_none());
    done(s);
}

#[test]
fn agents_may_not_type_a_nextcloud_password() {
    let mut s = with_server("nextcloud-agents");
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    let params = json!({"account": "sample", "login": "ana", "password": TYPED});
    let refused = s.agent_may_run("nextcloud.signInPassword", &params).unwrap_err();
    assert!(refused.contains("File › Info"), "{refused}");
    assert!(!refused.contains(TYPED));
    assert!(s.agent_command("nextcloud.signInPassword").is_err(), "never offered to agents");
    for id in ["nextcloud.settings", "nextcloud.signIn", "nextcloud.cancelSignIn", "nextcloud.signOut", "talk.createMeeting"] {
        assert!(s.agent_command(id).is_ok(), "{id}");
    }
    let spec = s.registry().get("nextcloud.signInPassword").cloned().unwrap();
    assert!(spec.asks.is_some() && !spec.params.contains(TYPED));

    // The window's own: the password goes to the worker as a secret, and nowhere else.
    let answer = s.run("nextcloud.signInPassword", &params).unwrap();
    assert!(!answer.to_string().contains(TYPED));
    let jobs = nextcloud_jobs(&mut s);
    let [Job::NextcloudSignInPassword { account, login, password }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((account.id.as_str(), login.as_str(), password.0.as_str()), ("sample", "ana", TYPED));
    assert!(!format!("{jobs:?}").contains(TYPED), "a secret's Debug says nothing");
    assert_eq!(config(&s).nextcloud_user, None, "who it is comes with the answer");
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    for (path, bytes) in files_under(&root) {
        assert!(!bytes.windows(TYPED.len()).any(|w| w == TYPED.as_bytes()), "{} holds the typed password", path.display());
    }
    for bad in [json!({"account": "sample", "login": "", "password": TYPED}), json!({"account": "sample", "login": "ana", "password": ""})] {
        assert!(matches!(s.run("nextcloud.signInPassword", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    done(s);
}

/// A sign-in that ends after the account's server changed, went, or the account itself went:
/// nothing is kept, and it is undone at the server it was made on, so the app password neither
/// stays there nor goes to another server.
#[test]
fn a_sign_in_ending_after_its_server_changed_keeps_nothing() {
    let mut s = with_server("nextcloud-late-sign-in");
    s.run("nextcloud.signIn", &json!({"account": "sample"})).unwrap();
    s.run("nextcloud.settings", &json!({"account": "sample", "server": "https://talk.example.net"})).unwrap();
    nextcloud_jobs(&mut s);
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    assert_eq!(config(&s).nextcloud_user, None);
    let jobs = nextcloud_jobs(&mut s);
    assert!(!jobs.iter().any(|j| matches!(j, Job::NextcloudCheck { account } if account.nextcloud_user.is_some())), "{jobs:?}");
    // Undone where it was made: revoked at the old server, never sent to the new one.
    let undone = quatrelle_model::AccountConfig { nextcloud: Some(SERVER.into()), nextcloud_user: Some("ana".into()), ..config(&s) };
    assert_eq!(jobs, [Job::NextcloudSignOut { account: undone }]);
    assert!(matches!(s.run("nextcloud.signIn", &json!({"account": "sample"})), Err(CmdError::Disabled(_))), "not before it is undone");
    s.apply(Event::NextcloudSignedOut { account: "sample".into(), error: None });
    s.run("nextcloud.signIn", &json!({"account": "sample"})).unwrap();
    // A sign-in whose server went with it: nothing kept, nothing asked of any server but its own.
    s.run("nextcloud.settings", &json!({"account": "sample", "server": ""})).unwrap();
    nextcloud_jobs(&mut s);
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: "https://talk.example.net".into(), user: Some("ana".into()), error: None });
    assert_eq!(config(&s).nextcloud_user, None);
    assert!(
        matches!(&nextcloud_jobs(&mut s)[..], [Job::NextcloudSignOut { account }] if account.nextcloud.as_deref() == Some("https://talk.example.net"))
    );
    // A refusal from the old server says nothing about the account's of now.
    s.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    s.apply(Event::NextcloudSignedIn {
        account: "sample".into(),
        server: "https://talk.example.net".into(),
        user: None,
        error: Some(NextcloudError::SignIn),
    });
    assert!(s.nextcloud_of("sample").is_none_or(|n| n.error.is_none()));
    done(s);
}

/// While a sign-out of the account hasn't answered, it isn't signed in to again: the sign-out
/// would forget, and revoke at the old server, what the new sign-in keeps.
#[test]
fn signing_in_waits_for_the_sign_out() {
    let mut s = with_server("nextcloud-sign-out-first");
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    s.run("nextcloud.signOut", &json!({"account": "sample"})).unwrap();
    nextcloud_jobs(&mut s);
    let typed = json!({"account": "sample", "login": "ana", "password": TYPED});
    assert!(matches!(s.run("nextcloud.signIn", &json!({"account": "sample"})), Err(CmdError::Disabled(_))));
    assert!(matches!(s.run("nextcloud.signInPassword", &typed), Err(CmdError::Disabled(_))));
    assert!(nextcloud_jobs(&mut s).is_empty());
    s.apply(Event::NextcloudSignedOut { account: "sample".into(), error: None });
    s.run("nextcloud.signIn", &json!({"account": "sample"})).unwrap();
    assert_eq!(nextcloud_jobs(&mut s).len(), 1);
    done(s);
}

/// The sample with its server, the organization's token accepted there as `ana`, Talk chatting.
fn token_signed_in(name: &str) -> Session {
    let mut s = with_server(name);
    let caps = NextcloudCaps { talk: true, event_rooms: true, chat: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: Some("ana".into()) });
    s
}

#[test]
fn a_token_user_counts_as_signed_in() {
    let mut s = with_server("nextcloud-token-user");
    assert!(!s.nextcloud_signed_in("sample"));
    assert_eq!(s.nextcloud_user("sample"), None);
    assert!(matches!(s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"})), Err(CmdError::Disabled(_))));
    let mut s = token_signed_in("nextcloud-token-user-2");
    assert!(s.nextcloud_signed_in("sample"));
    assert_eq!(s.nextcloud_user("sample"), Some("ana"));
    assert_eq!(config(&s).nextcloud_user, None, "nothing written to the settings");
    assert!(s.talk_available());
    // The Talk meeting button is on.
    s.take_jobs();
    s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::TalkCreate { .. })));
    // The conversations start with that user.
    let started: Vec<_> = s
        .take_jobs()
        .into_iter()
        .chain(token_signed_in("nextcloud-token-user-3").take_jobs())
        .filter_map(|j| match j {
            Job::Talk { job: quatrelle_model::pim::talk::Job::Start { user, .. } } => Some(user),
            _ => None,
        })
        .collect();
    assert_eq!(started, ["ana"]);
    // A password sign-in's user comes first.
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("bob".into()), error: None });
    assert_eq!(s.nextcloud_user("sample"), Some("bob"));
    // The check that no longer says who: the token isn't counted any more.
    let mut s = token_signed_in("nextcloud-token-user-4");
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: None, error: Some(NextcloudError::SignIn), token_user: None });
    assert!(!s.nextcloud_signed_in("sample"));
    done(s);
}

#[test]
fn a_lapsed_token_asks_again_once() {
    let mut s = token_signed_in("nextcloud-token-lapsed");
    s.take_jobs();
    let p = json!({"summary": "Budget", "start": "2026-10-21T09:00"});
    let first = s.run("talk.createMeeting", &p).unwrap()["ask"].as_u64().unwrap();
    let second = s.run("talk.createMeeting", &p).unwrap()["ask"].as_u64().unwrap();
    s.take_jobs();
    s.apply(Event::TalkCreated { ask: first, meeting: None, error: Some(NextcloudError::SignIn) });
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudCheck { account: config(&s) }]);
    assert_eq!(s.nextcloud_user("sample"), None, "the token is no longer counted");
    s.apply(Event::TalkCreated { ask: second, meeting: None, error: Some(NextcloudError::SignIn) });
    assert!(nextcloud_jobs(&mut s).is_empty(), "no second check, so no loop");
    done(s);
}

#[test]
fn allowing_the_nextcloud_site_checks_again() {
    let mut s = with_server("nextcloud-trust-check");
    s.run("account.trustDomain", &json!({"account": "sample", "domain": "other.example.net"})).unwrap();
    assert!(nextcloud_jobs(&mut s).is_empty(), "another site: nothing to check");
    s.run("account.trustDomain", &json!({"account": "sample", "domain": "cloud.example.org"})).unwrap();
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudCheck { account: config(&s) }]);
    done(s);
}

#[test]
fn a_new_browser_sign_in_checks_the_nextcloud_again() {
    let mut s = with_server("nextcloud-oidc-check");
    s.apply(Event::SignedIn { account: "sample".into(), user: None });
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudCheck { account: config(&s) }]);
    let mut s = sample_session("nextcloud-oidc-none");
    s.apply(Event::SignedIn { account: "sample".into(), user: None });
    assert!(nextcloud_jobs(&mut s).is_empty(), "no Nextcloud, nothing to check");
    done(s);
}

/// The server away as the session opens (no network yet, a VPN still connecting, the server in
/// maintenance): it is asked again, later each time it fails, and at once as the account comes
/// online. Nothing asked it again before a restart, and Talk stayed off all session.
#[test]
fn a_check_failed_for_want_of_the_server_is_asked_again() {
    let mut s = with_server("nextcloud-check-again");
    s.set_clock(NOW, 0);
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    nextcloud_jobs(&mut s);
    let away = |e: NextcloudError| Event::NextcloudChecked { account: "sample".into(), caps: None, error: Some(e), token_user: None };
    let checks = |s: &mut Session, at: i64| {
        s.set_clock(at, 0);
        s.tick();
        nextcloud_jobs(s)
    };
    s.apply(away(NextcloudError::Network("no route to the server".into())));
    assert!(checks(&mut s, NOW).is_empty(), "not at once");
    assert_eq!(checks(&mut s, NOW + 30), [Job::NextcloudCheck { account: config(&s) }]);
    assert!(checks(&mut s, NOW + 40).is_empty(), "once");
    // Failed again: later.
    s.apply(away(NextcloudError::Failed("The Nextcloud server is in maintenance; try again later".into())));
    assert!(checks(&mut s, NOW + 80).is_empty());
    assert_eq!(checks(&mut s, NOW + 100), [Job::NextcloudCheck { account: config(&s) }]);
    // Failed again; the account's connection comes back: at once.
    s.apply(away(NextcloudError::Busy { retry_after: None }));
    s.apply(Event::Status { account: "sample".into(), status: SyncStatus::Offline });
    s.apply(Event::Status { account: "sample".into(), status: SyncStatus::Online { at: NOW + 101 } });
    assert_eq!(checks(&mut s, NOW + 101), [Job::NextcloudCheck { account: config(&s) }]);
    // Back: nothing more is asked.
    let caps = NextcloudCaps { talk: true, chat: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    assert!(checks(&mut s, NOW + 100_000).is_empty());
    // A refused sign-in is the user's to settle: not asked again by itself.
    s.apply(away(NextcloudError::SignIn));
    assert!(checks(&mut s, NOW + 200_000).is_empty());
    done(s);
}

/// Working offline, a check waiting isn't asked; back online, it is.
#[test]
fn a_check_waiting_is_not_asked_while_working_offline() {
    let mut s = with_server("nextcloud-check-offline");
    s.set_clock(NOW, 0);
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: None, error: Some(NextcloudError::Network("down".into())), token_user: None });
    nextcloud_jobs(&mut s);
    s.set_work_offline(true);
    s.set_clock(NOW + 3_600, 0);
    s.tick();
    assert!(nextcloud_jobs(&mut s).is_empty());
    s.set_work_offline(false);
    s.tick();
    assert_eq!(nextcloud_jobs(&mut s), [Job::NextcloudCheck { account: config(&s) }]);
    done(s);
}
