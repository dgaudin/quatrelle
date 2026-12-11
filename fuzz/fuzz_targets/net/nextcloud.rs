// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud's answers: an OCS envelope's data, a Login Flow's start (the page to open and where
//! to poll, both of the server's own origin, a usable token) and its end (the server signed in
//! to of that origin, a usable login name and app password), and why a request was refused
//! (401 a sign-in to make again, else its words on one line). Neither the app password nor the
//! poll token ever shows in a log. The same bytes as text: a server's address as it is typed or
//! read from a file (kept as https, of its own origin, kept again unchanged, its app password's
//! name the same) and a Talk link (its origin the link's, its token a token). The bytes as a
//! folder's listing (WebDAV's `PROPFIND`): at most `MAX_ENTRIES` entries, each a plain path right
//! in the folder listed, its name shown safely, folders first. The bytes as JSON: a share (a public
//! link only with a valid token, a plain path, a real end day, a bounded note) and the sharing
//! settings of the capabilities (no link unless they say so).
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::job::cloud::{LinkPolicy, MAX_ENTRIES, MAX_LINK_NOTE, valid_date, valid_share_token};
use quatrelle_model::{NextcloudError, nextcloud_secret, same_origin, talk_link_parts, valid_nextcloud_base, valid_talk_token};
use quatrelle_net::nextcloud::{link_of, link_policy_of, listing_of, login_answer_of, login_flow_of, ocs_data, refusal_of};

/// The servers the answers are read for, the first byte choosing.
const BASES: [&str; 3] = ["https://cloud.example.org", "https://example.org/nextcloud", "https://[::1]:8443"];

/// The status the first two bytes give (`200` when there are none).
fn status_of(data: &[u8]) -> u16 {
    match data {
        [a, b, ..] => u16::from_be_bytes([*a, *b]),
        [a] => u16::from(*a),
        [] => 200,
    }
}

fuzz_target!(|data: &[u8]| {
    let base = BASES[usize::from(data.first().copied().unwrap_or_default()) % BASES.len()];
    let body = data.get(2..).unwrap_or_default();
    let _ = ocs_data(body);
    let _ = ocs_data(data);
    if let Ok(flow) = login_flow_of(body, base) {
        assert!(same_origin(&flow.login, base), "{base}");
        let shown = format!("{flow:?}");
        assert!(shown.contains("login: \"<redacted>\"") && shown.contains("poll_token: Secret(<redacted>)"), "{shown}");
    }
    if let Ok((login, password)) = login_answer_of(body, base) {
        // Only an answer whose server is this one's origin gives a sign-in.
        let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let server = v.get("server").and_then(serde_json::Value::as_str).unwrap_or_default();
        assert!(same_origin(server, base), "{server:?} for {base}");
        assert!(!login.is_empty() && login.chars().count() <= 255, "{login:?}");
        assert!(!login.chars().any(|c| c.is_control() || c == ':'), "{login:?}");
        assert!(!password.0.is_empty() && password.0.len() <= 1024);
        assert_eq!(format!("{password:?}"), "Secret(<redacted>)");
    }
    if let Ok(text) = std::str::from_utf8(data) {
        if let Some(kept) = valid_nextcloud_base(text) {
            assert!(same_origin(&kept, &kept), "a base of no origin: {kept:?}");
            assert!(same_origin(&kept, text.trim()), "{text:?} kept as {kept:?}");
            assert!(kept.starts_with("https://") && !kept.ends_with('/') && !kept.contains(['?', '#']), "{kept:?}");
            assert_eq!(valid_nextcloud_base(&kept).as_deref(), Some(kept.as_str()), "kept again otherwise: {text:?}");
            assert_eq!(nextcloud_secret(&kept), nextcloud_secret(text), "another app password for {text:?}");
        }
        if let Some((origin, token)) = talk_link_parts(text) {
            assert!(same_origin(&origin, text), "{origin:?} for {text:?}");
            assert!(valid_talk_token(&token), "{token:?}");
        }
        for base in BASES {
            assert_eq!(same_origin(text, base), same_origin(base, text), "{text:?} and {base}");
            // One app password per origin: the keychain's name follows the origin, both ways.
            if same_origin(text, base) {
                assert_eq!(nextcloud_secret(text), nextcloud_secret(base), "{text:?} and {base}");
            }
        }
    }
    // A listing, under the user's files of the base's own path, of the root or of a folder.
    let under = base.split_once("://").and_then(|(_, rest)| rest.find('/').and_then(|at| rest.get(at..))).unwrap_or_default();
    let root = format!("{under}/remote.php/dav/files/ana");
    let folder = if data.get(1).copied().unwrap_or_default() % 2 == 0 { "/" } else { "/Documents" };
    let listing = listing_of(&String::from_utf8_lossy(body), &root, folder);
    assert_eq!(listing.path, folder);
    assert!(listing.entries.len() <= MAX_ENTRIES && (!listing.more || listing.entries.len() == MAX_ENTRIES));
    for entry in &listing.entries {
        let (parent, last) = entry.path.rsplit_once('/').unwrap_or_default();
        assert_eq!(if parent.is_empty() { "/" } else { parent }, folder, "{:?}", entry.path);
        assert!(!last.is_empty() && last.len() <= 255 && last != "." && last != ".." && !last.contains('\\'), "{:?}", entry.path);
        assert!(!entry.path.chars().any(char::is_control), "{:?}", entry.path);
        assert!(!entry.name.is_empty(), "{:?}", entry.path);
        assert!(!entry.name.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')), "{:?}", entry.name);
    }
    assert!(listing.entries.windows(2).all(|w| w[0].folder >= w[1].folder), "folders first");
    // A share, alone or in a list, and the sharing settings, at the root or where they belong.
    let json: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let shares = std::iter::once(&json).chain(json.as_array().into_iter().flatten());
    for link in shares.filter_map(link_of) {
        assert!(valid_share_token(&link.at.token), "{:?}", link.at.token);
        assert!(link.at.path.starts_with('/') && link.at.path.len() > 1, "{:?}", link.at.path);
        assert!(!link.at.path.split('/').skip(1).any(|s| s.is_empty() || s == "." || s == ".."), "{:?}", link.at.path);
        assert!(!link.at.path.chars().any(|c| c.is_control() || c == '\\'), "{:?}", link.at.path);
        assert!(link.rights.expires.as_deref().is_none_or(valid_date), "{:?}", link.rights.expires);
        assert!(link.rights.note.chars().count() <= MAX_LINK_NOTE);
    }
    for caps in [json.clone(), serde_json::json!({"capabilities": {"files_sharing": json}})] {
        let policy = link_policy_of(&caps);
        if !policy.allowed {
            assert_eq!(policy, LinkPolicy::default());
        }
        assert!(policy.expire_days.is_none_or(|d| (1..=36_500).contains(&d)), "{:?}", policy.expire_days);
    }
    let status = status_of(data);
    match refusal_of(status, body) {
        NextcloudError::SignIn => assert_eq!(status, 401),
        NextcloudError::Refused { status: s, message } => {
            assert_eq!(s, status);
            assert!(!message.is_empty() && message.chars().count() <= 300, "{message:?}");
            assert!(!message.chars().any(char::is_control), "{message:?}");
            assert_eq!(message.trim(), message, "{message:?}");
        }
        other => panic!("{other:?}"),
    }
});
