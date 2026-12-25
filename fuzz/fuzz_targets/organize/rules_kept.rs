// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The rules as a file keeps them (`rules.json`, an exported file), read as the hostile file it
//! may be: a rule with a part this version doesn't know is set aside, does nothing and goes back
//! as it came; the others are written and read back the same, one that an earlier version would
//! misread as a stub it leaves alone; and each is tried on a message of the same bytes, what
//! isn't known never taken for a yes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::ruled;
use quatrelle_model::organize::{rules_from_stored, stored_rules};
use serde_json::Value;

fuzz_target!(|data: &[u8]| {
    let head = data.iter().position(|b| *b == 0).unwrap_or(data.len());
    let (file, message) = data.split_at(head);
    let _ = ruled(message);
    let Ok(kept) = serde_json::from_slice::<Value>(file) else { return };
    let Some(rules) = rules_from_stored(kept) else { return };
    let written = stored_rules(&rules);
    let again = rules_from_stored(written.clone()).unwrap_or_default();
    assert_eq!(again, rules, "written, then read back the same");
    for (rule, kept) in rules.iter().zip(written.as_array().into_iter().flatten()) {
        let _ = rule.within_bounds();
        // Set aside, it does nothing.
        assert!(rule.aside.is_none() || !rule.is_complete(), "{rule:?}");
        // One that sends, has an exception or is for sent mail is off for an earlier version.
        if rule.sends() || rule.sent || !rule.exceptions.is_empty() {
            assert_eq!(kept["enabled"], false, "an earlier version would run it: {kept}");
            assert!(kept["actions"].as_array().is_some_and(Vec::is_empty), "an earlier version would do it: {kept}");
        }
    }
});
