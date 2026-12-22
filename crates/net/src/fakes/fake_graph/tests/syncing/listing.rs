// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder listing over the fake Graph server says which of the other mailboxes opened in the
//! account it couldn't list, so that what such a mailbox held isn't taken for gone.

use super::*;

/// A mailbox this account may not open is said (by its address), and only it: the one it may
/// open lists.
#[test]
fn a_graph_listing_says_which_mailbox_it_couldnt_open() {
    let support = "support@contoso.example";
    let boss = "boss@contoso.example";
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.shared = vec![support.into()];
    d.shared_folder(support, "Inbox", None, Some("inbox"));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let listed = crate::graph::list_folders(&c, &mut crate::jmap::State::on_its_own(), "a1", &[support.into(), boss.into()]).unwrap();
    assert_eq!(listed.missed, crate::graph::Missed { shared: vec![boss.into()], ..Default::default() });
    assert!(listed.folders.iter().any(|f| f.path == "support@contoso.example/Inbox"), "the others still list");
}

/// A shared mailbox Microsoft 365 won't open says why: no Full Access to it (refused, or nothing
/// of it comes back), no such mailbox, or anything else. Refused for want of rights, a sign-in
/// that didn't grant reading other people's mailboxes has that to approve.
#[test]
fn a_graph_listing_says_why_a_mailbox_couldnt_be_opened() {
    use quatrelle_model::job::SharedRefusal::{NoAccess, NotFound, ToApprove, Unknown};
    let [support, boss, empty, nobody, odd] = ["support", "boss", "empty", "nobody", "odd"].map(|who| format!("{who}@contoso.example"));
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.shared = vec![support.clone(), empty.clone()];
    d.shared_folder(&support, "Inbox", None, Some("inbox"));
    d.users_refused = vec![(nobody.clone(), 404), (odd.clone(), 400)];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let asked = [support.clone(), boss.clone(), empty.clone(), nobody.clone(), odd.clone()];
    let listed = crate::graph::list_folders(&c, &mut crate::jmap::State::on_its_own(), "a1", &asked).unwrap();
    assert_eq!(listed.refused, [(boss, NoAccess), (empty, NoAccess), (nobody, NotFound), (odd, Unknown)]);
    assert!(listed.folders.iter().any(|f| f.path == format!("{support}/Inbox")), "the others still open");
    let granted = |scopes: &str| crate::graph::shared_refusal_granted(NoAccess, scopes);
    assert_eq!(granted("https://graph.microsoft.com/Mail.ReadWrite offline_access"), ToApprove);
    assert_eq!(granted("https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.ReadWrite.Shared"), NoAccess);
    assert_eq!(granted("Mail.ReadWrite.Shared"), NoAccess);
    assert_eq!(granted(""), NoAccess, "nothing said granted tells nothing");
    assert_eq!(crate::graph::shared_refusal_granted(NotFound, "Mail.ReadWrite"), NotFound);
}
