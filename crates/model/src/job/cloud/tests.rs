// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the files of the user's own Nextcloud: tokens, dates, links more open than asked,
//! refusals, and what is never written of a link's password.

use super::*;
use crate::job::NextcloudCaps;

fn rights(edit: bool, no_download: bool, expires: Option<&str>) -> LinkRights {
    LinkRights { edit, no_download, expires: expires.map(str::to_string), note: String::new() }
}

fn link(rights: LinkRights, protected: bool) -> SharedLink {
    SharedLink { at: LinkId { id: 7, token: "Ab3".into(), path: "/Plans/site.pdf".into() }, rights, protected }
}

#[test]
fn a_share_token_is_plain() {
    assert!(valid_share_token("aB3_-x9"));
    assert!(!valid_share_token(""));
    assert!(!valid_share_token("a/b"));
    assert!(!valid_share_token(&"a".repeat(65)));
    assert!(valid_share_token(&"a".repeat(64)));
    assert!(!valid_share_token("é"));
}

#[test]
fn a_link_is_built_from_the_base() {
    assert_eq!(public_link("https://cloud.example/nc", "Ab3"), "https://cloud.example/nc/s/Ab3");
    assert_eq!(public_link("https://cloud.example/nc/", "Ab3"), "https://cloud.example/nc/s/Ab3");
}

#[test]
fn a_date_is_a_real_one() {
    assert!(valid_date("2027-01-10"));
    assert!(valid_date("2028-02-29"));
    assert!(!valid_date("2027-02-30"));
    assert!(!valid_date("10/01/2027"));
    assert!(!valid_date("2027-1-10"));
    assert!(!valid_date(""));
}

#[test]
fn a_link_more_open_than_asked_is_seen() {
    let asked = rights(false, true, Some("2027-01-10"));
    assert!(!looser(&asked, true, &link(asked.clone(), true)), "the same link isn't more open");
    assert!(!looser(&asked, true, &link(rights(false, true, Some("2027-01-09")), true)), "an earlier end isn't more open");
    assert!(looser(&asked, true, &link(rights(true, true, Some("2027-01-10")), true)), "edit given unasked");
    assert!(looser(&asked, true, &link(rights(false, false, Some("2027-01-10")), true)), "download allowed");
    assert!(looser(&asked, true, &link(rights(false, true, None), true)), "no end");
    assert!(looser(&asked, true, &link(rights(false, true, Some("2027-01-11")), true)), "a later end");
    assert!(looser(&asked, true, &link(rights(false, true, Some("someday")), true)), "an end not understood");
    assert!(looser(&asked, true, &link(asked.clone(), false)), "a password asked but not set");
    assert!(!looser(&asked, false, &link(asked.clone(), false)), "no password asked");
    let open = rights(true, false, None);
    assert!(!looser(&open, false, &link(rights(false, true, Some("2027-01-10")), true)), "closer than asked is fine");
}

#[test]
fn every_job_has_its_refusal() {
    let account = crate::AccountConfig { id: "a1".into(), ..Default::default() };
    let at = LinkId { id: 7, token: "Ab3".into(), path: "/Plans/site.pdf".into() };
    macro_rules! err {
        () => {
            Err(NextcloudError::SignIn)
        };
    }
    let cases = [
        (Job::List { ask: 1, account: account.clone(), path: "/".into() }, Event::Listed { ask: 1, account: "a1".into(), result: err!() }),
        (
            Job::Share {
                ask: 2,
                account: account.clone(),
                path: "/Plans/site.pdf".into(),
                label: "Plans".into(),
                rights: LinkRights::default(),
                password: Some(Secret("hunter22".into())),
            },
            Event::Shared { ask: 2, account: "a1".into(), result: err!() },
        ),
        (Job::Check { ask: 3, account: account.clone(), link: at.clone() }, Event::Checked { ask: 3, account: "a1".into(), result: err!() }),
        (
            Job::Set { ask: 4, account: account.clone(), link: at.clone(), rights: LinkRights::default(), password: PasswordChange::Remove },
            Event::Set { ask: 4, account: "a1".into(), result: err!() },
        ),
        (Job::Unshare { account: account.clone(), link: at.clone() }, Event::Unshared { account: "a1".into(), link: at.clone(), result: err!() }),
        (Job::Fetch { ask: 5, account: account.clone(), path: "/a.txt".into() }, Event::Fetched { ask: 5, account: "a1".into(), result: err!() }),
        (
            Job::Upload { ask: 6, account: account.clone(), file: "/tmp/big.bin".into(), folder: "/Sent attachments".into() },
            Event::Uploaded { ask: 6, account: "a1".into(), result: err!() },
        ),
    ];
    for (job, want) in cases {
        let transfer = matches!(job, Job::Fetch { .. } | Job::Upload { .. });
        assert_eq!(job.is_transfer(), transfer);
        assert_eq!(job.refused(NextcloudError::SignIn), want);
    }
}

#[test]
fn old_caps_read_without_links() {
    let caps: NextcloudCaps = serde_json::from_str(r#"{"talk":true}"#).unwrap();
    assert!(!caps.links.allowed);
    assert!(!NextcloudCaps::default().links.allowed);
}

#[test]
fn a_password_change_never_shows_its_secret() {
    let j = serde_json::to_string(&PasswordChange::Set(Secret("hunter22".into()))).unwrap();
    assert!(!j.contains("hunter22"));
    let share = crate::Job::Cloud {
        job: Job::Share {
            ask: 1,
            account: Default::default(),
            path: "/a".into(),
            label: String::new(),
            rights: LinkRights::default(),
            password: Some(Secret("hunter22".into())),
        },
    };
    assert!(!serde_json::to_string(&share).unwrap().contains("hunter22"));
    assert!(!format!("{share:?}").contains("hunter22"));
}
