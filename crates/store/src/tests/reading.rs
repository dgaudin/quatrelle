// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Store tests: a copy that only reads ([`Store::reading`]), as AI agents' reads beside the
//! window's session have it.

use super::*;

/// Everything it would change is refused, the files left as they were; it reads what the store
/// it was made from writes, then and later.
#[test]
fn a_copy_that_only_reads_changes_nothing() {
    let s = Store::memory();
    s.save_doc("rules.json", &["one"]).unwrap();
    s.save_account_doc("a1", "pim.json", &["meeting"]).unwrap();
    let before = s.snapshot(|_| true);
    let r = s.reading();
    assert!(r.only_reads() && !s.only_reads());
    assert!(r.save_doc("rules.json", &["two"]).is_err());
    assert!(r.save_account_doc("a1", "pim.json", &["other"]).is_err());
    assert!(r.save_folders("a1", &[]).is_err());
    assert!(r.remove_account_doc("a1", "pim.json").is_err());
    assert!(r.set_doc_aside("rules.json").is_err());
    assert!(r.remove_account("a1").is_err());
    assert!(r.set_online_only("a1", true).is_err() && !s.is_online_only("a1"));
    assert_eq!(s.snapshot(|_| true), before, "nothing changed");
    s.save_doc("rules.json", &["three"]).unwrap();
    assert_eq!(r.load_doc::<Vec<String>>("rules.json").unwrap(), ["three"], "it reads what's written since");
}
