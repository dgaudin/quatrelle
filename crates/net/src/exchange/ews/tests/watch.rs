// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: the rule watch's other signals, read as Exchange answers — the schema's requests, a page
//! at a time, the names asked for, only who may read the Inbox.

use super::*;
use crate::fakes::fake_ews::Delegation;
use quatrelle_model::job::{Level, Permission, Rights, Who};
use quatrelle_model::organize::rulewatch::signals::{SignalKind, SignalReason, audit_signals};

fn client(d: crate::fakes::fake_ews::Data) -> (crate::fakes::fake_ews::Server, Client) {
    let server = crate::fakes::fake_ews::serve(d);
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let c = Client::connect(&server.url, &user, crate::fakes::fake_ews::PASSWORD, "riley@contoso.example").unwrap();
    (server, c)
}

fn given(who: Who, rights: Rights) -> Permission {
    Permission { who, rights, said: None, unreadable: false }
}

fn person(address: &str) -> Who {
    Who::User { address: address.into(), name: String::new(), sid: String::new() }
}

/// Every signal reads, by the requests the schema takes: the delegates, who may read the Inbox
/// (not who only sees it, as sharing a subfolder needs), the mail folders hidden (by their names;
/// not the server's own settings folders), the associated rule items.
#[test]
fn the_watch_reads_the_other_signals() {
    let mut d = crate::fakes::fake_ews::Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.delegation = Delegation::of(&["assistant@corp.example", "evil@outside.test"]);
    let visible = Rights { folder_visible: true, ..Default::default() };
    d.acl.sets.push((
        inbox,
        vec![
            given(Who::Default, Level::Reviewer.rights().unwrap()),
            given(person("bob@other.test"), Level::Editor.rights().unwrap()),
            given(person("carol@corp.example"), visible),
            given(person("dan@corp.example"), Level::Contributor.rights().unwrap()),
        ],
    ));
    d.hidden_folders = vec![("Quick Step Settings".into(), "IPF.Configuration".into()), ("Secret stash".into(), "IPF.Note".into())];
    d.associated = vec!["rule-item-1".into()];
    let (_server, c) = client(d);
    let s = c.watch_signals(true);
    assert_eq!(s.delegates.ok.as_deref(), Some(&["assistant@corp.example".to_string(), "evil@outside.test".to_string()][..]), "{:?}", s.delegates);
    let perms = s.permissions.ok.as_ref().unwrap_or_else(|| panic!("{:?}", s.permissions));
    assert!(perms.iter().any(|p| p.user == "Default" && p.level == "Reviewer"), "{perms:?}");
    assert!(perms.iter().any(|p| p.user == "bob@other.test"), "{perms:?}");
    assert!(!perms.iter().any(|p| p.user.starts_with("carol") || p.user.starts_with("dan")), "seeing or dropping in reads nothing: {perms:?}");
    assert_eq!(s.hidden_folders.ok.as_deref(), Some(&["Secret stash".to_string()][..]), "{:?}", s.hidden_folders);
    assert!(s.associated_rules.ok.as_ref().is_some_and(|a| a.iter().any(|x| x.contains("rule-item-1"))), "{:?}", s.associated_rules);
    // The OOF signal reads too (disabled by default in the fake).
    assert!(s.oof.ok.as_ref().is_some_and(|o| !o.enabled));
    // Not asked: no value, no error.
    let s2 = c.watch_signals(false);
    assert!(s2.associated_rules.ok.is_none() && s2.associated_rules.error.is_none());
    // And the audit says what is worth reporting.
    let f = audit_signals(None, &s);
    assert!(f.iter().any(|x| x.signal == SignalKind::Delegates && matches!(&x.reason, SignalReason::NewDelegate(a) if a == "evil@outside.test")));
    assert!(f.iter().any(|x| x.signal == SignalKind::Permissions && matches!(&x.reason, SignalReason::OpenPermission { .. })));
    assert!(f.iter().any(|x| x.signal == SignalKind::Folders));
    assert!(f.iter().any(|x| x.signal == SignalKind::AssociatedRules));
}

/// A mailbox without delegates has none (Exchange then answers no message at all): never
/// « unavailable ».
#[test]
fn a_mailbox_without_delegates_has_none() {
    let mut d = crate::fakes::fake_ews::Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let (_server, c) = client(d);
    let s = c.watch_signals(false);
    assert_eq!(s.delegates.ok.as_deref(), Some(&[][..]), "{:?}", s.delegates);
    assert_eq!(s.permissions.ok.as_deref(), Some(&[][..]), "Default and Anonymous with no right read nothing: {:?}", s.permissions);
}

/// Hundreds of folders are read a page at a time, each page after the last one read: three
/// requests for 250, not one per folder past the first hundred.
#[test]
fn hundreds_of_folders_are_read_a_page_at_a_time() {
    let mut d = crate::fakes::fake_ews::Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.hidden_folders = (0..250).map(|i| (format!("Hidden {i}"), "IPF.Note".to_string())).collect();
    d.associated = (0..150).map(|i| format!("rule-{i}")).collect();
    let (server, c) = client(d);
    let s = c.watch_signals(true);
    assert_eq!(s.hidden_folders.ok.as_ref().map(Vec::len), Some(250), "{:?}", s.hidden_folders.error);
    assert_eq!(s.associated_rules.ok.as_ref().map(Vec::len), Some(100), "capped: {:?}", s.associated_rules.error);
    assert_eq!(server.data.lock().unwrap().watch_pages, 3 + 1, "three pages of folders, one of items (capped)");
}

#[test]
fn a_refused_signal_is_an_error_not_a_silent_empty_one() {
    let mut d = crate::fakes::fake_ews::Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.refuse_ops = vec!["GetDelegate".into(), "FindFolder".into()];
    let (_server, c) = client(d);
    let s = c.watch_signals(false);
    assert!(s.delegates.error.as_deref().is_some_and(|e| e.contains("ErrorAccessDenied")), "{:?}", s.delegates.error);
    assert!(s.hidden_folders.error.as_deref().is_some_and(|e| e.contains("ErrorAccessDenied")), "{:?}", s.hidden_folders.error);
    // The others still read.
    assert!(s.permissions.ok.is_some());
}
