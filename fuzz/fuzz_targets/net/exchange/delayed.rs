// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Delay Delivery on Exchange and Microsoft 365, its answers read as hostile: a message looked for
//! by its Message-ID in the server's Outbox and Sent Items (EWS's `FindItem`, Graph's listing)
//! and a draft read back with the time it's to go at (EWS's `GetItem`, Graph's message). Never a
//! panic: a message is found
//! only when it has an id and the very Message-ID asked (brackets aside), among the first few
//! listed; a time is kept only when it's that very time and the message still a draft.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::{ews, graph};
use serde_json::Value;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    // The Message-ID asked: the input's first line (as a server could echo it), or a plain one.
    let mid = text.lines().next().map(|l| l.trim().trim_matches(['<', '>'])).filter(|l| !l.is_empty()).unwrap_or("1@studio.example");
    let root = ews::parse(&text);
    for m in ews::messages(&root) {
        let held = ews::held_listed(m, mid);
        assert!(held.len() <= ews::HELD_LOOKED_AT && held.iter().all(|h| !h.id.trim().is_empty()), "found without an id: {held:?}");
        for at in [0, 1_797_584_400, i64::MAX, -1] {
            if ews::time_kept(m, at) {
                assert!(m.find("IsDraft").is_some_and(|d| d.text.trim() == "true"), "kept on a message that isn't a draft");
            }
        }
    }
    let _ = ews::held_listed(&root, mid);
    let Ok(v) = serde_json::from_slice::<Value>(data) else { return };
    if graph::held_listed(&v, mid) {
        let listed = v["value"].as_array().map(Vec::as_slice).unwrap_or_default();
        let ok = listed.iter().take(graph::HELD_LOOKED_AT).any(|m| {
            m["id"].as_str().is_some_and(|i| !i.trim().is_empty())
                && m["internetMessageId"].as_str().is_some_and(|g| {
                    let g = g.trim();
                    g.strip_prefix('<').and_then(|g| g.strip_suffix('>')).unwrap_or(g).trim() == mid
                })
        });
        assert!(ok, "found without its id or its Message-ID: {v}");
    }
    for at in [0, 1_797_584_400, i64::MAX, -1] {
        if graph::time_kept(&v, at) {
            assert_eq!(v["isDraft"].as_bool(), Some(true), "kept on a message that isn't a draft: {v}");
        }
    }
});
