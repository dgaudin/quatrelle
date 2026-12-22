// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The carnet of a transfer between accounts (`transfers/<lot>.json`), read back as a hostile
//! cache file: refused or within its limits, never a panic; what is read is written and read
//! again the same, its steps stay within their sizes, and what it says of a message on its way
//! never makes a copy that was there before pass for that message's.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::MAX_ARCHIVE_BATCH;
use quatrelle_model::job::transfer::{StepOf, TRANSFER_STEP_MESSAGES, TransferLot, TransferState, Verdict, sending_verdict};

fuzz_target!(|data: &[u8]| {
    let Ok(lot) = TransferLot::from_json(data) else { return };
    assert!(lot.entries.len() <= MAX_ARCHIVE_BATCH, "{} messages", lot.entries.len());
    let again = TransferLot::from_json(&lot.to_json()).expect("a carnet written is read back");
    assert_eq!(again, lot);
    for of in [StepOf::Waiting, StepOf::Staged] {
        let step = lot.step(of);
        assert!(step.len() <= TRANSFER_STEP_MESSAGES && step.iter().all(|i| *i < lot.entries.len()));
        let left = lot.entries.iter().any(|e| matches!((of, &e.state), (StepOf::Waiting, TransferState::Waiting) | (StepOf::Staged, TransferState::Staged)));
        assert_eq!(step.is_empty(), !left, "one at least when any is left");
    }
    for e in &lot.entries {
        if let TransferState::Sending { before, tries, .. } = &e.state {
            let size = e.size.unwrap_or(0);
            let there: Vec<(String, u64)> = before.iter().map(|id| (id.clone(), size)).collect();
            assert!(!matches!(sending_verdict(before, &there, size, *tries), Verdict::Filed(_)), "a copy there before is not ours");
        }
    }
});
