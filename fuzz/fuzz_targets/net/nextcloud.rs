// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud's answers: an OCS envelope's data, a Login Flow's start (the page to open and where
//! to poll, both of the server's own origin, a usable token) and its end (the server signed in
//! to of that origin, a usable login name and app password), and why a request was refused
//! (401 a sign-in to make again, else its words on one line). Neither the app password nor the
//! poll token ever shows in a log. The same bytes as text: a server's address as it is typed or
//! read from a file (kept as https, of its own origin, kept again unchanged, its app password's
//! name the same) and a Talk link (its origin the link's, its token a token).
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::{NextcloudError, nextcloud_secret, same_origin, talk_link_parts, valid_nextcloud_base, valid_talk_token};
use quatrelle_net::nextcloud::{login_answer_of, login_flow_of, ocs_data, refusal_of};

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
