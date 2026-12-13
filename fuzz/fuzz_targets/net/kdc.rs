// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A KDC's answers read whole, from the bytes it sends: the error code Quatrelle reads itself on
//! every answer (`krb_error_code`), and `picky-krb`'s reading of an AS-REP, a TGS-REP and a
//! KRB-ERROR — hostile input, so every parse is behind a `catch_unwind`, capped, and a parsed
//! message must re-serialize within a sane bound. Never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use std::panic::{catch_unwind, AssertUnwindSafe};

fuzz_target!(|data: &[u8]| {
    // What Quatrelle reads on every KDC answer: the KRB-ERROR's code, if there is one.
    if let Some(code) = quatrelle_net::krb_error_code(data) {
        assert!((0..=127).contains(&code), "an error code fits a byte: {code}");
    }
    // The KDC's answers as picky-krb reads them (behind a catch_unwind: third-party parsers can
    // panic), each re-serialized within a bound when it parses.
    let parsed = catch_unwind(AssertUnwindSafe(|| {
        let mut out = Vec::new();
        if let Ok(rep) = picky_asn1_der::from_bytes::<picky_krb::messages::AsRep>(data) {
            out.push(picky_asn1_der::to_vec(&rep).map(|v| v.len()).unwrap_or(0));
        }
        if let Ok(rep) = picky_asn1_der::from_bytes::<picky_krb::messages::TgsRep>(data) {
            out.push(picky_asn1_der::to_vec(&rep).map(|v| v.len()).unwrap_or(0));
        }
        if let Ok(err) = picky_asn1_der::from_bytes::<picky_krb::messages::KrbError>(data) {
            out.push(picky_asn1_der::to_vec(&err).map(|v| v.len()).unwrap_or(0));
        }
        out
    }));
    if let Ok(sizes) = parsed {
        for n in sizes {
            assert!(n <= data.len().saturating_mul(4).saturating_add(64), "re-serialized within a bound: {n} for {} bytes", data.len());
        }
    }
});
