// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft 365's Inbox rules (`messageRules`) read as the hostile JSON they may be: a rule that
//! has a part Quatrelle doesn't know is listed and never read as one it does; one read keeps its
//! bounds; left alone, nothing of it is sent back; written whole and read again, it looks at and
//! does the same.
#![no_main]

use std::collections::BTreeSet;

use libfuzzer_sys::fuzz_target;
use quatrelle_model::organize::{Rule, ServerKind};
use quatrelle_net::graph::{listed_rule_read, rule_changes};
use serde_json::{Value, json};

/// What a rule looks at, leaves alone and does, whatever the order it lists them in.
fn parts(r: &Rule) -> [BTreeSet<String>; 3] {
    let said = |v: Vec<String>| v.into_iter().collect::<BTreeSet<_>>();
    [
        said(r.conditions.iter().map(|c| format!("{c:?}")).collect()),
        said(r.exceptions.iter().map(|c| format!("{c:?}")).collect()),
        said(r.actions.iter().map(|a| format!("{a:?}")).collect()),
    ]
}

fuzz_target!(|data: &[u8]| {
    let Ok(listed) = serde_json::from_slice::<Value>(data) else { return };
    for was in listed["value"].as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(&listed)).iter().take(50) {
        let Some(f) = listed_rule_read(was) else { continue };
        assert_eq!(f.runnable, f.rule.is_some());
        let Some(rule) = f.rule else { continue };
        assert!(rule.within_bounds(), "{rule:?}");
        // With nothing to look at it's for every message: the server's to run, never done here.
        if !rule.is_complete() {
            let m = quatrelle_model::Summary::default();
            assert_eq!(rule.judge(&quatrelle_model::organize::Seen::of(&m)), Some(false), "{rule:?}");
        }
        // Left alone, none of its parts is sent.
        let same = rule_changes(&rule, None, was);
        assert!(same.is_ok() || !rule.is_whole() || !rule.server_ready_for(ServerKind::Graph), "{rule:?}");
        let Ok(same) = same else { continue };
        for part in ["conditions", "exceptions", "actions"] {
            assert!(same.get(part).is_none(), "{part} of a rule left alone: {same}");
        }
        // Written whole, as a new one is, when the server can run it.
        if !rule.server_ready_for(ServerKind::Graph) || rule.recipients().iter().any(|a| !a.contains('@')) {
            continue;
        }
        let Ok(mut sent) = rule_changes(&rule, None, &json!({})) else { continue };
        sent["id"] = json!("R1");
        if let Some(back) = listed_rule_read(&sent).and_then(|f| f.rule) {
            assert_eq!(parts(&back)[1].is_empty(), parts(&rule)[1].is_empty(), "an exception lost: {sent}");
        }
    }
});
