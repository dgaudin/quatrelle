// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tests of the jobs, events and changes: what's logged of them, what's never written.

use super::*;
use crate::Flag;

#[test]
fn a_change_is_summed_up_without_a_subject_or_an_address() {
    let key = |folder: &str, uid: u32| MessageKey { account: "me@studio.example".into(), folder: folder.into(), validity: 1, uid };
    let mv = Op::Move { keys: vec![key("INBOX", 1), key("INBOX", 2), key("Sent", 3)], to: "Archive".into() };
    assert_eq!(mv.summary(), "Move of 3 messages in INBOX, Sent");
    let flag = Op::SetFlag { keys: vec![key("INBOX", 1)], flag: Flag::Seen, on: true, all: false };
    assert_eq!(flag.summary(), "SetFlag of 1 message in INBOX");
    assert_eq!(Op::EmptyFolder { path: "Trash".into() }.summary(), "EmptyFolder of Trash");
    assert!(!mv.summary().contains("studio.example"));
    let renamed = Op::RenameCalendar { calendar: "AAMk1".into(), name: "Dentist and Ana".into() };
    assert_eq!(renamed.summary(), "RenameCalendar", "a calendar's name stays out of the log");
}

#[test]
fn secrets_never_print() {
    let j = Job::Start { account: AccountConfig::default(), password: Some(Secret::from("hunter2")) };
    assert!(!format!("{j:?}").contains("hunter2"));
    let e = Event::Decrypted { key: MessageKey::default(), ask: 0, content: Some(Private(b"the plan".to_vec())), authenticated: true, error: None };
    assert!(!format!("{e:?}").contains("the plan"), "what decrypted mail says never prints");
    let j = Job::Pgp {
        account: AccountConfig::default(),
        work: PgpWork::Import { file: Private(b"-----BEGIN PGP PRIVATE KEY BLOCK-----".to_vec()), passphrase: Secret::from("hunter2") },
    };
    let shown = format!("{j:?}");
    assert!(!shown.contains("hunter2") && !shown.contains("45, 45"), "neither the passphrase nor the key file: {shown}");
    let j = Job::Pgp {
        account: AccountConfig::default(),
        work: PgpWork::Backup { fingerprint: "AB".into(), passphrase: Secret::from("correct horse"), path: "/tmp/k.asc".into() },
    };
    assert!(!format!("{j:?}").contains("correct horse") && !serde_json::to_string(&j).unwrap().contains("correct horse"));
}

/// What is written of a job or an event holds no secret either: a log or a file made of one
/// says that there was one, and no more.
#[test]
fn secrets_never_serialize() {
    let meeting = WebexMeeting {
        id: "m1".into(),
        web_link: "https://acme.webex.com/acme/j.php?MTID=m1".into(),
        meeting_number: "2623456701".into(),
        password: Secret::from("Xy7qT2"),
        sip_address: String::new(),
    };
    let j = serde_json::to_string(&Job::SetWebexSecret { secret: Secret::from("hunter2") }).unwrap();
    let e = serde_json::to_string(&Event::WebexCreated { ask: 1, meeting: Some(meeting), error: None }).unwrap();
    for (written, secret) in [(j, "hunter2"), (e, "Xy7qT2")] {
        assert!(!written.contains(secret), "{written}");
        assert!(written.contains("<redacted>"), "the field is there, masked: {written}");
    }
    assert_eq!(serde_json::to_string(&Secret::default()).unwrap(), "\"\"", "none to hide");
}

#[test]
fn days() {
    for ok in ["2026-10-15", "2024-02-29", "2000-02-29"] {
        assert!(is_day(ok), "{ok}");
    }
    for bad in ["2026-02-29", "1900-02-29", "2026-13-01", "2026-1-01", "26-10-15", "2026-10-15T00", "", "2026-10-00", "abcd-ef-gh"] {
        assert!(!is_day(bad), "{bad}");
    }
}

/// Waiting for the user's answer about another server is no more online than waiting for a
/// password.
#[test]
fn waiting_for_trust_is_not_online() {
    let s = SyncStatus::NeedsTrust { site: "office365.com".into() };
    assert_eq!(s.is_online(), SyncStatus::NeedsPassword { error: String::new() }.is_online());
    assert!(!s.is_online());
    assert_eq!(serde_json::to_value(&s).unwrap()["state"], "needsTrust");
}

#[test]
fn jobs_serialize_tagged() {
    let j = Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() };
    let v = serde_json::to_value(&j).unwrap();
    assert_eq!(v["job"], "syncFolder");
    assert_eq!(serde_json::from_value::<Job>(v).unwrap(), j);
    assert_eq!(j.account(), "a1");
}

#[test]
fn a_flag_change_reads_and_writes_as_before_unless_it_is_to_all() {
    let old = r#"{"op":"setFlag","keys":[{"account":"a","folder":"INBOX","validity":1,"uid":7}],"flag":"answered","on":true}"#;
    let op: Op = serde_json::from_str(old).unwrap();
    assert!(matches!(op, Op::SetFlag { all: false, .. }));
    assert_eq!(serde_json::to_string(&op).unwrap(), old, "written byte for byte as 1.5.0 writes it");
    let Op::SetFlag { keys, flag, on, .. } = op else { panic!() };
    let all = serde_json::to_string(&Op::SetFlag { keys, flag, on, all: true }).unwrap();
    assert!(all.ends_with(r#""on":true,"all":true}"#), "{all}");
}

#[test]
fn moments() {
    assert_eq!(moment("2026-12-04T14:00:00Z"), Some(1_796_392_800));
    assert_eq!(moment("1970-01-01T00:00:00Z"), Some(0));
    for bad in [
        "2026-12-04T14:00:00",
        "2026-12-04T24:00:00Z",
        "2026-12-04T14:00:60Z",
        "2026-02-30T14:00:00Z",
        "2026-12-04 14:00:00Z",
        "",
        "2026-12-04",
        "2026-12-04T1é:00:00Z",
    ] {
        assert_eq!(moment(bad), None, "{bad}");
    }
    assert_eq!(moment("2026-12-04T14:00:00Z").map(crate::dates::utc_stamp).as_deref(), Some("2026-12-04T14:00:00Z"));
}

#[test]
fn a_typed_nextcloud_password_never_shows_in_debug() {
    let j = Job::NextcloudSignInPassword { account: AccountConfig::default(), login: "ana".into(), password: Secret::from("hunter2") };
    assert!(!format!("{j:?}").contains("hunter2"));
}

/// Each server's app password has its own name in the keychain: the same for two addresses of
/// one origin, another for another server.
#[test]
fn each_nextcloud_server_keeps_its_own_app_password() {
    let one = nextcloud_secret("https://cloud.example.org");
    assert_eq!(one, "nextcloud https://cloud.example.org");
    for same in ["https://Cloud.Example.org/nextcloud/", "HTTPS://cloud.example.org:443", " https://cloud.example.org "] {
        assert_eq!(nextcloud_secret(same), one, "{same}");
    }
    assert_eq!(nextcloud_secret("https://cloud.example.org:8443/nc"), "nextcloud https://cloud.example.org:8443");
    for other in ["https://talk.example.net", "https://cloud.example.org:8443", "http://cloud.example.org", ""] {
        assert_ne!(nextcloud_secret(other), one, "{other}");
    }
    assert_eq!(nextcloud_secret("https://u:p@cloud.example.org"), nextcloud_secret("not an address"), "none of a server's");
    assert_ne!(nextcloud_secret(""), NEXTCLOUD_SECRET);
}

#[test]
fn a_nextcloud_address_and_login_read_from_a_file_are_checked() {
    let a = AccountConfig { nextcloud: Some("https://cloud.example.org".into()), nextcloud_user: Some("ana".into()), ..AccountConfig::default() };
    let back: AccountConfig = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    assert_eq!((back.nextcloud.as_deref(), back.nextcloud_user.as_deref()), (Some("https://cloud.example.org"), Some("ana")));
    let mut v = serde_json::to_value(&a).unwrap();
    v["nextcloud"] = "http://u:p@evil.test/".into();
    v["nextcloud_user"] = "a\nb".into();
    let hostile: AccountConfig = serde_json::from_value(v).unwrap();
    assert_eq!((hostile.nextcloud, hostile.nextcloud_user), (None, None));
    // A login name is one Nextcloud's Basic sign-in can carry: not empty, no `:`, at most 255.
    for bad in ["", "a:b", "x".repeat(256).as_str()] {
        let mut v = serde_json::to_value(&a).unwrap();
        v["nextcloud_user"] = bad.into();
        assert_eq!(serde_json::from_value::<AccountConfig>(v).unwrap().nextcloud_user, None, "{bad:?}");
    }
    assert!(!serde_json::to_string(&AccountConfig::default()).unwrap().contains("nextcloud"));
}

#[test]
fn secret_refuses_what_isnt_a_string() {
    assert!(serde_json::from_str::<Secret>("12").is_err());
    assert!(serde_json::from_str::<Secret>("null").is_err());
    assert!(serde_json::from_str::<Secret>("[\"a\"]").is_err());
    assert_eq!(serde_json::from_str::<Secret>("\"pw\"").unwrap().0.as_str(), "pw");
}

#[test]
fn secret_field_has_room() {
    let mut field = Secret::field();
    let before = field.0.as_ptr();
    for _ in 0..200 {
        field.0.push('x');
    }
    assert_eq!(field.0.len(), 200);
    assert_eq!(field.0.as_ptr(), before, "typing never moves the text");
}
