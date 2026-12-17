// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Nextcloud's Client Push says: the bytes as its channel reads them (WebSocket frames,
//! within the channel's bounds), never a panic and at most 64 signals; the same bytes as one
//! word of the channel; and as the server's capabilities, whose announced addresses are used
//! only on the account's own server, encrypted (`wss://` and `https://` on `cloud.example`).
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::nextcloud::{PushOffer, PushSignal, push_endpoints_of, push_frames_of, push_signal_of};

/// The account's server.
const BASE: &str = "https://cloud.example";

/// Whether `url` is of `scheme` on the account's host, its port the default one: unwritten, said,
/// or left empty after its colon (an empty port is the scheme's own, as in any URL).
fn on_the_account_server(url: &str, scheme: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix(scheme) else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    matches!(authority, "cloud.example" | "cloud.example:" | "cloud.example:443")
}

fuzz_target!(|data: &[u8]| {
    assert!(push_frames_of(data).len() <= 64);

    if let Ok(text) = std::str::from_utf8(data) {
        let signal = push_signal_of(text);
        let word = match signal {
            PushSignal::Authenticated => Some("authenticated"),
            PushSignal::Notifications => Some("notify_notification"),
            PushSignal::Files => Some("notify_file"),
            PushSignal::Other => None,
        };
        // A word counts only when it is the whole text.
        if let Some(word) = word {
            assert_eq!(text, word);
        }
    }

    if let Ok(capabilities) = serde_json::from_slice::<serde_json::Value>(data)
        && let PushOffer::Offered(at) = push_endpoints_of(&capabilities, BASE)
    {
        assert!(on_the_account_server(&at.websocket, "wss://"), "{:?}", at.websocket);
        assert!(on_the_account_server(&at.pre_auth, "https://"), "{:?}", at.pre_auth);
    }
});
