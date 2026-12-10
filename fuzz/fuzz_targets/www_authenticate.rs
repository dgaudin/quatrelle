// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A server's `WWW-Authenticate` header values (one per line of input), read whole: every
//! challenge, their parameters in any order, quoted values with escapes — within the caps, never
//! a panic, never a slice off a char boundary.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let headers: Vec<String> = text.split('\n').map(str::to_string).collect();
    let cs = quatrelle_net::http::challenges(&headers);
    for c in &cs {
        // Read every parameter, whatever its name's case; re-serialize for the coverage.
        for (k, v) in &c.params {
            let _ = c.param(k);
            let _ = v.len();
        }
        let _ = format!("{c:?}");
    }
});
