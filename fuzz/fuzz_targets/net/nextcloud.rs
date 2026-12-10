// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud's answers: an OCS envelope's data, a Login Flow's start (the page to open and where
//! to poll, both of the server's own origin, a usable token) and its end (the server signed in
//! to of that origin, a usable login name and app password), and why a request was refused
//! (401 a sign-in to make again, else its words on one line). Neither the app password nor the
//! poll token ever shows in a log.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::{NextcloudError, same_origin};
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
