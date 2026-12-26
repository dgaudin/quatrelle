// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An IMAP account's subscriptions: asked of the server, kept with the account once it took them.

use quatrelle_model::addr::subscriptions::ServerFolder;
use quatrelle_model::{AccountConfig, Folder, Job, Security, ServerConfig, SyncStatus};

use super::*;

fn folder(path: &str) -> Folder {
    let role = if path == "INBOX" { FolderRole::Inbox } else { FolderRole::Other };
    Folder { account: "a1".into(), path: path.into(), delimiter: Some('/'), selectable: true, role, ..Default::default() }
}

fn listed(path: &str, subscribed: bool) -> ServerFolder {
    ServerFolder { path: path.into(), delimiter: Some('/'), role: folder(path).role, subscribed }
}

fn session(tag: &str) -> Session {
    let store = temp(tag);
    let at = ServerConfig { host: "imap.example.org".into(), port: 993, security: Security::Tls };
    let config = AccountConfig { id: "a1".into(), email: "me@example.org".into(), imap: at.clone(), smtp: at, ..Default::default() };
    store.save_accounts(&[config]).unwrap();
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.apply(Event::Folders { account: "a1".into(), folders: ["INBOX", "Films", "Films/Old"].map(folder).into() });
    s.apply(Event::Status { account: "a1".into(), status: SyncStatus::Online { at: NOW } });
    s.take_jobs();
    s
}

/// What the server was asked: the number, the changes and whether the subscribed ones alone show.
fn asked(s: &mut Session) -> Vec<(u64, Vec<(String, bool)>, Option<bool>)> {
    let jobs = s.take_jobs().into_iter();
    jobs.filter_map(|j| if let Job::Subscriptions { ask, set, only, .. } = j { Some((ask, set, only)) } else { None }).collect()
}

fn kept(s: &Session) -> Vec<String> {
    s.store.as_ref().unwrap().load_accounts().unwrap()[0].hidden_folders.clone()
}

#[test]
fn unsubscribing_is_kept_once_the_server_took_it() {
    let mut s = session("unsubscribe");
    s.run("folder.unsubscribe", &json!({"folder": "Films"})).unwrap();
    let (ask, set, only) = asked(&mut s).remove(0);
    assert_eq!((&set, only), (&vec![("Films".to_string(), false)], None));
    assert!(kept(&s).is_empty(), "nothing before the server's answer");
    // Refused: said, and the folder stays.
    s.apply(Event::Subscriptions { account: "a1".into(), ask, folders: None, done: vec![], only: None, error: Some("no".into()) });
    assert!(kept(&s).is_empty() && s.notices.pop().is_some_and(|n| n.error));
    // Taken: kept, said, and the folders are listed again.
    s.apply(Event::Subscriptions { account: "a1".into(), ask, folders: None, done: set, only: None, error: None });
    assert_eq!(kept(&s), ["Films"]);
    assert!(s.notices.pop().is_some_and(|n| !n.error && n.text.contains("still on the server")));
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncAll { .. })));
    // Gone from the server since, as the worker found listing: forgotten, with nothing to list again.
    let gone = vec![("Films".to_string(), true)];
    s.apply(Event::Subscriptions { account: "a1".into(), ask: 0, folders: None, done: gone, only: None, error: None });
    assert!(kept(&s).is_empty() && s.notices.is_empty());
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::SyncAll { .. })));
    // The folder renamed: what's hidden inside it follows.
    s.accounts[0].config.hidden_folders = vec!["Films/Old".into()];
    s.run("folder.rename", &json!({"folder": "Films", "name": "Movies"})).unwrap();
    assert_eq!(kept(&s), ["Movies/Old"]);
    done(s);
}

#[test]
fn the_window_lists_the_servers_folders_and_changes_only_those() {
    let mut s = session("subscriptions");
    s.run("folder.subscriptions", &json!({})).unwrap();
    let (first, set, _) = asked(&mut s).remove(0);
    assert!(set.is_empty(), "opening it changes nothing");
    let wanted = json!({"subscribe": ["Elsewhere"], "unsubscribe": ["Films"], "only": true});
    assert!(matches!(s.run("folder.setSubscriptions", &wanted), Err(CmdError::Disabled(_))), "not before the answer");
    let folders = vec![listed("INBOX", true), listed("Films", true), listed("Elsewhere", false)];
    let answer = |ask, done, only| Event::Subscriptions { account: "a1".into(), ask, folders: Some(folders.clone()), done, only, error: None };
    s.apply(answer(first, vec![], None));
    assert_eq!(s.subscriptions.as_ref().unwrap().folders.as_ref().unwrap().len(), 3);
    // A name the server didn't list, or a folder the mail needs: refused whole, nothing asked.
    for bad in [json!({"subscribe": ["Made up"]}), json!({"unsubscribe": ["INBOX"]}), json!({"unsubscribe": "Films"}), json!({"unsubscribe": [3]})] {
        assert!(s.run("folder.setSubscriptions", &bad).is_err(), "{bad}");
    }
    assert!(asked(&mut s).is_empty());
    s.run("folder.setSubscriptions", &wanted).unwrap();
    let (second, set, only) = asked(&mut s).remove(0);
    assert_eq!((set.len(), only), (2, Some(true)));
    // An answer to another request doesn't touch the window; the account keeps what was taken.
    s.apply(answer(first, vec![], None));
    assert!(s.subscriptions.as_ref().unwrap().loading);
    s.run("folder.closeSubscriptions", &json!({})).unwrap();
    s.apply(answer(second, set, only));
    assert!(s.account("a1").unwrap().config.subscribed_only);
    assert_eq!(kept(&s), ["Films"]);
    done(s);
}

#[test]
fn only_an_imap_account_online_has_them() {
    let mut s = session("subscriptions-refused");
    s.apply(Event::Status { account: "a1".into(), status: SyncStatus::Offline });
    let refused = |s: &mut Session| {
        for c in ["folder.subscriptions", "folder.unsubscribe", "folder.setSubscriptions"] {
            assert!(matches!(s.run(c, &json!({"folder": "Films", "only": true})), Err(CmdError::Disabled(_))), "{c}");
        }
        assert!(asked(s).is_empty());
    };
    refused(&mut s);
    s.apply(Event::Status { account: "a1".into(), status: SyncStatus::Online { at: NOW } });
    s.accounts[0].config.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into());
    refused(&mut s);
    done(s);
}
